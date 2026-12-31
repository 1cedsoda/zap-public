// --- case: ok
// A phase-1 guard decides structure, a phase-2 guard adds relations and facts; `match` as a statement.
use std::units::*
use std::electrical::*
use std::passive::{Resistor, TestPoint}

enum Mode { Single, Double }
module Stage(pullup: Bool = true, mode: Mode = Double) {
  port v: Net
  port s: Net
  when pullup { let r = Resistor(value: 10kΩ) { a: v, b: s } }
  when v.voltage in 3V .. 3.6V { require(s, voltage: <= 3.6V) }
  match mode {
    Single => { let t = TestPoint() { p: s } }
    Double => { let t: [TestPoint; 2] = TestPoint() { p: s } }
  }
}
module Main() {
  port v: Net { voltage: 3.3V ± 5% }
  port s: Net { voltage: 3.3V }
  let a = Stage() { v: v, s: s }
}

// --- case: undecided
use std::units::*
use std::electrical::*
module Main() {
  net v { voltage: 3V .. 5V }
  when v.voltage >= 4V { v.current in <= 1A } //~ warning guard.undecided
}

// --- case: too_late
use std::units::*
use std::electrical::*
use std::passive::TestPoint
module Main() {
  net v { voltage: 5V }
  when v.voltage >= 4V { let t = TestPoint() { p: v } } //~ error phase.too_late
}

// --- case: query
// A condition over nets reads the design without the blocks of `when`; one over parameters decides structure.
use std::units::*
use std::electrical::*
use std::passive::{Resistor, TestPoint}
module Main() {
  net v { voltage: 5V }
  net g
  let r = Resistor(value: 10kΩ) { a: v, b: g }
  when (nets where voltage >= 3V).len == 1 { g.voltage = 0V }
  when (Resistor where value >= 5kΩ).len > 0 { let t = TestPoint() { p: v } }
  assert g.voltage == 0V and (TestPoint where true).len == 1
}

// --- case: query_too_late
use std::units::*
use std::electrical::*
use std::passive::TestPoint
module Main() {
  net v { voltage: 5V }
  when (nets where voltage >= 3V).len == 1 { let t = TestPoint() { p: v } } //~ error phase.too_late
}

// --- case: query_circle
use std::electrical::*
use std::passive::TestPoint
module Main() {
  net v
  when (TestPoint where true).len == 0 { let t = TestPoint() { p: v } } //~ error elab.cycle
}

// --- case: later_phase
// The router finds the width of a net.
use std::units::*
use std::electrical::*
module Main() {
  net v
  when v.width >= 1mm { v.current in <= 1A } //~ warning guard.undecided
}
