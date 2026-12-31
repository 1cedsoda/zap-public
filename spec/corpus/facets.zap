// --- case: ok
// One module in several files: they share its names, and each has the namespace of its facet.
use std::units::*
use std::electrical::Net
use std::passive::Resistor

module Main(gap: Length = 3mm) {
  port a: Net
  port b: Net
  let r: [Resistor; 2] = Resistor(value: 1kΩ) { a: a, b: b }
}
// --- file: case.pcb.zap
place(r[0], at: (0mm, 0mm))
place(r[1], at: (gap, 0mm), side: bottom)
// --- file: case.sch.zap
place(r[0], at: (10mm, 10mm), mirror: true)
// --- file: case.mech.zap
body(cuboid(from: (0mm, 0mm, 0mm), to: (gap, 1mm, 1mm)))
// --- file: case.doc.zap
section("Operation", "Two resistors.")

// --- case: layout_in_circuit
use std::units::*
use std::layout
use std::electrical::Net
use std::passive::TestPoint

module Main() {
  port a: Net
  let t = TestPoint() { p: a }
  layout::place(t, at: (0mm, 0mm)) //~ error facet.file
}

// --- case: wrong_file
// A line copied from the schematic into the layout file names the other function and does not type-check.
use std::electrical::Net
use std::passive::TestPoint

module Main() {
  port a: Net
  let t = TestPoint() { p: a }
}
// --- file: case.pcb.zap
place(t, at: (0mm, 0mm), mirror: true) //~ error type.mismatch
let u = TestPoint() { p: a } //~ error facet.file

// --- case: shared_scope
// A `let` of a facet file lives in the module's scope.
use std::electrical::Net
use std::passive::TestPoint

module Main() {
  net gnd
  let t = TestPoint() { p: gnd }
}
// --- file: case.pcb.zap
let gnd = zone(t.p, on: top) //~ error name.duplicate

// --- case: sites
// A site belongs to its facet: the same call in two files is two facts, and the selector names the facet.
use std::units::*
use std::electrical::Net
use ./cell::Cell

module Main() {
  port a: Net
  let c = Cell() { a: a }
  override c#schematic::place@t { at: (50mm, 0mm) }
  override c#layout::place@t { rot: 90deg }
}
// --- file: cell.zap
use std::electrical::Net
use std::passive::TestPoint

module Cell() {
  port a: Net
  let t = TestPoint() { p: a }
  let u = TestPoint() { p: a }
}
// --- file: cell.pcb.zap
place(t, at: (1mm, 0mm))
near(t, u)
// --- file: cell.sch.zap
place(t, at: (10mm, 10mm))
near(t, u)
// --- case: no_module
// The layout file belongs to one module: `Case`, `Main`, or the only one of `case.zap`.
use std::electrical::Net
module A() { net x }
module B() { net x }
// --- file: case.pcb.zap
let shape = rect(1mm, 1mm) //~ error facet.no_module
