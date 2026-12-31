// --- case: ok
// Queries are values: module type, `instances`, `nets`, `ports`, `pins of`, set operations, `is` in a condition.
use std::units::*
use std::electrical::*
use std::passive::{Resistor, Capacitor}

module Main() {
  net v is Supply
  net g is Return
  net s { frequency: 60MHz }
  let r1 = Resistor(value: 1kΩ) { a: v, b: s }
  let r2 = Resistor(value: 10kΩ) { a: s, b: g }
  let c = Capacitor(value: 1nF) { a: s, b: g }

  let big = Resistor where value >= 5kΩ
  let fast = nets where frequency >= 50MHz
  let rails = nets where is Supply or is Return
  let rest = instances - Resistor
  assert big.len == 1 and fast.len == 1 and rails.len == 2 and rest.len == 1
  assert (pins of r1).len == 2
  assert (ports of c).len == 2
  require(fast, impedance: 50Ω ± 10%)
}

// --- case: unknown_member
use std::electrical::*
let q = nets where volts >= 3 //~ error name.unresolved

// --- case: not_a_query
use std::units::*
let q = 3V where is Supply //~ error type.mismatch
