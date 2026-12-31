// --- case: ok
// The style of the standard symbols for a scope and below: a module says it, a context over all.
use std::units::*
use std::electrical::Net
use std::passive::Resistor
use std::symbol::{Symbol, SymbolStyle}

module Half() {
  port a: Net
  port b: Net
  default Symbol(style: ansi)
  let r = Resistor(value: 1kΩ) { a: a, b: b }
}
module Main() {
  port vin: Net
  port gnd: Net
  net mid
  default Symbol(style: iec)
  let h = Half() { a: vin, b: mid }
  let r = Resistor(value: 1kΩ) { a: mid, b: gnd }
}
context Default { root: Main() }
context American extends Default {
  default Symbol(style: ansi)
}

// --- case: errors
use std::units::*
use std::electrical::Net
use std::passive::Resistor
use std::symbol::Symbol

module Main() {
  port vin: Net
  port gnd: Net
  default Symbol(style: iec) where 1 == 1 //~ error type.mismatch
  default Symbol(look: iec) //~ error elab.unknown_arg
  default Symbol(style: 3) //~ error type.mismatch
  let r = Resistor(value: 1kΩ) { a: vin, b: gnd }
}

// --- case: twice
use std::units::*
use std::electrical::Net
use std::passive::Resistor
use std::symbol::Symbol

module Main() {
  port vin: Net
  port gnd: Net
  default Symbol(style: iec)
  default Symbol(style: ansi) //~ error default.ambiguous
  let r = Resistor(value: 1kΩ) { a: vin, b: gnd }
}
