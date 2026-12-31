// --- case: ok
// Header parameters: discrete, open quantity, default over an earlier parameter, relation argument.
use std::units::*
use std::electrical::Net
use std::passive::Resistor

module Bank(
  /// How many resistors.
  n: Int = 2,
  total: Resistance,
  each: Resistance = total / n,
) {
  port a: Net
  port b: Net
  let r: [Resistor; n] = Resistor(value: each) { a: a, b: b }
}
module Main() {
  port x: Net
  port y: Net
  let s = Bank(total: 2kΩ ± 1%) { a: x, b: y }
  assert same(s.each, 1kΩ ± 1%)
}

// --- case: arguments
use std::units::*
use std::electrical::Net
use std::passive::{Resistor, Led}

module Main() {
  port a: Net
  port b: Net
  let r = Resistor(1kΩ) { a: a, b: b } //~ error elab.positional_arg
  let q = Resistor(ohms: 1kΩ) { a: a, b: b } //~ error elab.unknown_arg
  let d = Led() { anode: a, cathode: b } //~ error elab.missing_arg
}

// --- case: outer_read
// A default reads only earlier parameters of its own module.
use std::units::*
use std::electrical::Net
use std::passive::Resistor

let shop = 5%
module Cell(tol: Ratio = shop, v: Voltage = rail.voltage) { //~ error purity.outer_read
  port rail: Net
  let r = Resistor() { a: rail, b: rail }
}

// --- case: resolved
// `resolved` reads the caller's field after settling and may decide structure.
use std::units::*
use std::electrical::Net
use std::passive::Resistor

module Load(resolved i: Current) {
  port a: Net
  port b: Net
  let r: [Resistor; if i.max > 1A then 2 else 1] = Resistor(value: 1Ω) { a: a, b: b }
}
module Main() {
  port x: Net { current: 2A }
  port y: Net
  let l = Load(i: x.current) { a: x, b: y }
}

// --- case: too_late
// Without `resolved` a field cannot decide structure.
use std::units::*
use std::electrical::Net
use std::passive::Resistor

module Load(i: Current) {
  port a: Net
  port b: Net
  let r: [Resistor; if i.max > 1A then 2 else 1] = Resistor(value: 1Ω) { a: a, b: b }
}
module Main() {
  port x: Net { current: 2A }
  port y: Net
  let l = Load(i: x.current) { a: x, b: y } //~ error phase.too_late
}

// --- case: unsettled
// Two rounds that keep changing each other's structure never settle.
use std::units::*
use std::electrical::Net
use std::passive::Resistor

module Flip(resolved n: Current) {
  port a: Net
  port b: Net
  let r: [Resistor; if n.max > 1A then 0 else 1] = Resistor(value: 1Ω) { a: a, b: b }
  out total: Current = r.map((x) => 2A).sum()
}
module Main() {
  port x: Net
  port y: Net
  let f = Flip(n: f.total) { a: x, b: y } //~ error phase.unsettled
}
