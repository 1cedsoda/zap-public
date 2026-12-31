// --- case: own
// A panel that a project draws itself: two boards on it, a tab and a V-score between them, which the economic service refuses.
use std::units::*
use std::layout::*
use std::fab::JlcpcbStandard2L
use std::package::*
use std::passive::Resistor

board Main() { //~ error assembly.board "does not take a panel with V-scores"
  let near = Resistor(value: 10kΩ, package: Chip(I0402)) { a: nc, b: nc } //~ warning assembly.break_line
  let clear = Resistor(value: 10kΩ, package: Chip(I0402)) { a: nc, b: nc }
}
context Default {
  root: Main()
  target: JlcpcbStandard2L
  quantity: 10
  stages: [fab(Jlcpcb), smt(Jlcpcb)]
}
// --- file: case.pcb.zap
board_outline(rect(80mm, 40mm))
place(near, at: (0.9mm, 10mm))
place(clear, at: (-20mm, 10mm))
let score = break_line(from: (0mm, -20mm), to: (0mm, 20mm), by: score)
let tab = break_line(from: (30mm, -2mm), to: (30mm, 3mm))

// --- case: unknown
// A panel of a design that is not there says so, and nothing else.
use std::units::*
use std::panel::Panel

context Default { root: Panel(of: [Missing], array: (2, 1)) } //~ error name.unresolved
// --- case: solved
// The solver chooses the array; at most two boards of each design.
use std::units::*
use std::panel::Panel
use std::passive::Resistor

board Main() {
  let r = Resistor(value: 10kΩ) { a: nc, b: nc }
}
context Default { root: Panel(of: [Main], most: 2) }
// --- file: case.pcb.zap
board_outline(rect(40mm, 30mm))
place(r, at: (0mm, 0mm))
// --- case: pours_at_tabs
// Each board is poured before it has the holes that its tabs break at. A zone that ends farther from the edge is far enough.
use std::units::*
use std::electrical::Net
use std::panel::Panel
use std::fab::JlcpcbStandard2L
use std::passive::Resistor

board Main() {
  net gnd
  let r = Resistor(value: 10kΩ) { a: gnd, b: gnd }
}
context Default {
  root: Panel(of: [Main], array: (2, 1))
  target: JlcpcbStandard2L
}
// --- file: case.pcb.zap
board_outline(rect(40mm, 30mm))
place(r, at: (0mm, 0mm))
let near = zone(gnd, on: top, clearance: 0.3mm) //~ warning drc.hole_clearance "from the holes of `bites["
let far = zone(gnd, on: bottom, clearance: 0.3mm, area: rect(39mm, 29mm), islands: keep)
