// --- case: ok
// The layout file still names the old path; the move carries it.
use std::units::*
use std::electrical::Net
use std::passive::Resistor

module Main() {
  port a: Net
  port b: Net
  let r_in = Resistor(value: 10kΩ) { a: a, b: b }
  moved r1 -> r_in
}
// --- file: case.pcb.zap
place(r1, at: (1mm, 2mm))

// --- case: invalid
use std::units::*
use std::electrical::Net
use std::passive::Resistor

module Main() {
  port a: Net
  port b: Net
  let r = Resistor(value: 10kΩ) { a: a, b: b }
  moved r0 -> r9 //~ error moved.invalid
}

// --- case: stale
use std::units::*
use std::electrical::Net
use std::passive::Resistor

module Main() {
  port a: Net
  port b: Net
  let r = Resistor(value: 10kΩ) { a: a, b: b }
  moved r0 -> r //~ hint moved.stale
}
