// --- case: ok
// Emission and identity: a call emits, a `let` emits, passing a bound fact on does not emit it again.
use std::units::*
use std::electrical::*
use std::design::*
use std::passive::{Resistor, TestPoint}

fn both(a: Instance, b: Instance) -> [Note] { [note(a, "first"), note(b, "second")] }

module Channel() {
  port a: Net
  let r = Resistor(value: 1kΩ) { a: a, b: x }
  net x
  note(r, "inside")
}
module Main() {
  port a: Net
  let ch: [Channel; 2] = Channel() { a: a }
  let t = TestPoint() { p: a }
  let remark = note(t, "bound")
  let again = [remark]
  both(ch[0], ch[1])
  when false { note(t, "never") }
  require(a, voltage: <= 6V, level: abs_max)
  require(a, voltage: <= 5V)
}

// --- case: duplicate
use std::electrical::Net
use std::design::*
use std::passive::TestPoint

module Main() {
  port a: Net
  let t = TestPoint() { p: a }
  note(t, "one")
  note(t, "two") //~ error fact.duplicate
  let three = note(t, "three")
}

// --- case: conflict
// The parent's pose and the child's own pose differ: the error is at the inner fact.
use std::electrical::Net
use ./cell::Cell

module Main() {
  port a: Net
  let c = Cell() { a: a }
}
// --- file: case.pcb.zap
place(c.t, at: (2mm, 0mm))
place(c.t, rot: 0deg) //~ error fact.duplicate
// --- file: cell.zap
use std::electrical::Net
use std::passive::TestPoint

module Cell() {
  port a: Net
  let t = TestPoint() { p: a }
}
// --- file: cell.pcb.zap
place(t, at: (1mm, 0mm)) //~ error fact.conflict

// --- case: conflict_patched
// Replacing an inner fact is a written patch at its identity.
use std::units::*
use std::electrical::Net
use ./cell::Cell

module Main() {
  port a: Net
  let c = Cell() { a: a }
  override c#place@t { at: (2mm, 0mm), rot: 90deg }
}
// --- file: cell.zap
use std::electrical::Net
use std::passive::TestPoint

module Cell() {
  port a: Net
  let t = TestPoint() { p: a }
}
// --- file: cell.pcb.zap
place(t, at: (1mm, 0mm), locked: true)

// --- case: struct_marker
// A project declares a fact type of its own with the marker `fact(facet)`.
use std::electrical::Net
use std::passive::TestPoint

fact(circuit) struct Torque { at: Instance, turns: Int }
fn torque(at: Instance, turns: Int) -> Torque { Torque { at, turns } }

module Main() {
  port a: Net
  let t = TestPoint() { p: a }
  torque(t, 3)
}

// --- case: unknown_facet
fact(shape) struct Torque { turns: Int } //~ error kind.facet

// --- case: named_patched
// The `override` of a fact with a name sets its fields and the parameters of the function that states it.
use std::units::*
use std::electrical::Net
use std::passive::Resistor

module Main() {
  port a: Net
  port b: Net
  let r = Resistor(value: 1kΩ) { a: a, b: b }
  let s = Resistor(value: 1kΩ) { a: a, b: b }
  override #pour { clearance: 0.5mm, on: bottom }
  override #lane { width: 0.4mm, colour: "red" } //~ error elab.unknown_arg
}
// --- file: case.pcb.zap
let pour = zone(a, on: top, clearance: 0.2mm)
let lane = track([r.a, s.a], width: 0.2mm)
