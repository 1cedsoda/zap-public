// --- case: function
// The stricter of IPC-2221B and C, table 6-1, bare copper outside, up to 3050 m: 0.1 mm for 12 V, 0.64 mm for 60 V (C), 2.5 mm
// for 325 V, and inside 0.25 mm for 325 V. Of each pair the first keeps it and the second does not. For 12 V the fab asks for
// more.
use std::units::*
use std::electrical::*
use std::insulation::*
use std::fab::JlcpcbStandard4L
use std::passive::TestPoint

board Main() {
  net gnd is Return
  net v12 { voltage: 12V }
  net v60 { voltage: 60V }
  net v325 { voltage: 325V }
  // A net is on the board as soon as something hangs on it. These have no pad.
  let on: [TestPoint; 4] = TestPoint() { p: [gnd, v12, v60, v325] }
  // Nobody has to be protected here.
  insulation([v60, v325], class: functional)
}
context Default {
  root: Main()
  target: JlcpcbStandard4L
  environment: Environment { altitude: 3050m }
}
// --- file: case.pcb.zap
use std::layers::*
board_outline(rect(80mm, 80mm))
place(on, at: [(-30mm, 38mm), (-10mm, 38mm), (10mm, 38mm), (30mm, 38mm)])
let c1 = copper(gnd, on: top, shape: rect(2mm, 2mm, at: (-30mm, 30mm)))
let c2 = copper(v12, on: top, shape: rect(2mm, 2mm, at: (-27.9mm, 30mm)))
let c3 = copper(gnd, on: top, shape: rect(2mm, 2mm, at: (0mm, 30mm)))
let c4 = copper(v12, on: top, shape: rect(2mm, 2mm, at: (2.095mm, 30mm))) //~ warning spacing.function
let c5 = copper(gnd, on: top, shape: rect(2mm, 2mm, at: (-30mm, 15mm)))
let c6 = copper(v60, on: top, shape: rect(2mm, 2mm, at: (-27.36mm, 15mm)))
let c7 = copper(gnd, on: top, shape: rect(2mm, 2mm, at: (0mm, 15mm)))
let c8 = copper(v60, on: top, shape: rect(2mm, 2mm, at: (2.63mm, 15mm))) //~ warning spacing.function
let c9 = copper(gnd, on: top, shape: rect(2mm, 2mm, at: (-30mm, 0mm)))
let c10 = copper(v325, on: top, shape: rect(2mm, 2mm, at: (-25.5mm, 0mm)))
let c11 = copper(gnd, on: top, shape: rect(2mm, 2mm, at: (0mm, 0mm)))
let c12 = copper(v325, on: top, shape: rect(2mm, 2mm, at: (4.49mm, 0mm))) //~ warning spacing.function
let c13 = copper(gnd, on: inner(1), shape: rect(2mm, 2mm, at: (-30mm, -15mm)))
let c14 = copper(v325, on: inner(1), shape: rect(2mm, 2mm, at: (-27.75mm, -15mm)))
let c15 = copper(gnd, on: inner(1), shape: rect(2mm, 2mm, at: (0mm, -15mm)))
let c16 = copper(v325, on: inner(1), shape: rect(2mm, 2mm, at: (2.24mm, -15mm))) //~ warning spacing.function
// Two nets of one voltage have none between them.
let c17 = copper(v60, on: top, shape: rect(2mm, 2mm, at: (20mm, -30mm)))
let c18 = copper(v325, on: top, shape: rect(2mm, 2mm, at: (24.5mm, -30mm)))

// --- case: revision_b
// IPC-2221B alone: 0.6 mm for 60 V. Beyond 500 V the larger of the two ways to read the rate counts: inside, 600 V need
// 600 * 0.0025 mm and not 0.25 mm + 100 * 0.0025 mm.
use std::units::*
use std::electrical::*
use std::insulation::*
use std::fab::JlcpcbStandard4L
use std::passive::TestPoint

board Main() {
  net gnd is Return
  net v60 { voltage: 60V }
  net v600 { voltage: 600V }
  let on: [TestPoint; 3] = TestPoint() { p: [gnd, v60, v600] }
  insulation([v60, v600], class: functional)
}
context Default {
  root: Main()
  target: JlcpcbStandard4L
  environment: Environment { altitude: 3050m, ipc_2221: revision_b }
}
// --- file: case.pcb.zap
use std::layers::*
board_outline(rect(80mm, 80mm))
place(on, at: [(-30mm, 38mm), (0mm, 38mm), (30mm, 38mm)])
let c1 = copper(gnd, on: top, shape: rect(2mm, 2mm, at: (-30mm, 15mm)))
let c2 = copper(v60, on: top, shape: rect(2mm, 2mm, at: (-27.4mm, 15mm)))
let c3 = copper(gnd, on: top, shape: rect(2mm, 2mm, at: (0mm, 15mm)))
let c4 = copper(v60, on: top, shape: rect(2mm, 2mm, at: (2.59mm, 15mm))) //~ warning spacing.function
let c5 = copper(gnd, on: inner(1), shape: rect(2mm, 2mm, at: (-30mm, -15mm)))
let c6 = copper(v600, on: inner(1), shape: rect(2mm, 2mm, at: (-26.5mm, -15mm)))
let c7 = copper(gnd, on: inner(1), shape: rect(2mm, 2mm, at: (0mm, -15mm)))
let c8 = copper(v600, on: inner(1), shape: rect(2mm, 2mm, at: (3.49mm, -15mm))) //~ warning spacing.function
// --- case: barrier
// 230 V in overvoltage category II at pollution degree 2 on group IIIa: basic insulation needs 1.5 mm of clearance and 2.5 mm of
// creepage distance, reinforced 3 mm and 5 mm.
use std::units::*
use std::electrical::*
use std::insulation::*
use std::fab::JlcpcbStandard4L
use std::passive::TestPoint

board Main() {
  net line { voltage: -375V .. 375V }
  net gnd is Return
  net sense { voltage: 0V .. 5V }
  let on: [TestPoint; 3] = TestPoint() { p: [line, gnd, sense] }
  mains([line], nominal: 230V, category: cat_ii)
  insulation([line], class: basic, others: [sense])
  insulation([line], class: reinforced, others: [gnd])
}
context Default {
  root: Main()
  target: JlcpcbStandard4L
  environment: Environment { pollution: degree_2, altitude: 2000m, material: group_iiia }
}
// --- file: case.pcb.zap
use std::layers::*
let wide = slot(from: (-20mm, -8mm), to: (-20mm, 8mm), width: 1mm)
let narrow = slot(from: (0mm, -8mm), to: (0mm, 8mm), width: 0.8mm)
board_outline(rect(80mm, 80mm) - wide - narrow)
place(on, at: [(-30mm, 38mm), (0mm, 38mm), (30mm, 38mm)])
// 4 mm straight: enough through air, and the path around the slot is long enough. A narrow slot does not count.
let c1 = copper(line, on: top, shape: rect(2mm, 2mm, at: (-23mm, 0mm)))
let c2 = copper(gnd, on: top, shape: rect(2mm, 2mm, at: (-17mm, 0mm)))
let c3 = copper(line, on: top, shape: rect(2mm, 2mm, at: (-3mm, 0mm)))
let c4 = copper(gnd, on: top, shape: rect(2mm, 2mm, at: (3mm, 0mm))) //~ error spacing.creepage
let c5 = copper(line, on: top, shape: rect(2mm, 2mm, at: (20mm, 0mm)))
let c6 = copper(gnd, on: top, shape: rect(2mm, 2mm, at: (24.99mm, 0mm))) //~ error spacing.clearance
let c7 = copper(line, on: top, shape: rect(2mm, 2mm, at: (-30mm, 25mm)))
let c8 = copper(sense, on: top, shape: rect(2mm, 2mm, at: (-25.5mm, 25mm)))
let c9 = copper(line, on: top, shape: rect(2mm, 2mm, at: (0mm, 25mm))) //~ error spacing.creepage
let c10 = copper(sense, on: top, shape: rect(2mm, 2mm, at: (4.49mm, 25mm)))
// Inside there is no surface, and the clearance holds.
let c11 = copper(line, on: inner(1), shape: rect(2mm, 2mm, at: (-30mm, -25mm)))
let c12 = copper(gnd, on: inner(1), shape: rect(2mm, 2mm, at: (-25mm, -25mm)))
let c13 = copper(line, on: inner(1), shape: rect(2mm, 2mm, at: (0mm, -25mm)))
let c14 = copper(gnd, on: inner(1), shape: rect(2mm, 2mm, at: (4.99mm, -25mm))) //~ error spacing.clearance
// Over each other.
let c15 = copper(line, on: top, shape: rect(2mm, 2mm, at: (30mm, -25mm)))
let c16 = copper(sense, on: inner(1), shape: rect(2mm, 2mm, at: (30mm, -25mm))) //~ warning spacing.solid

// --- case: border
// To the outer edge, to a hole without copper, and over the edge to the other side: 1.6 mm down and 2 mm along.
use std::units::*
use std::electrical::*
use std::insulation::*
use std::mech::MountingHole
use std::fab::JlcpcbStandard2L
use std::passive::TestPoint

board Main() {
  net line { voltage: -375V .. 375V }
  net gnd is Return
  let screw = MountingHole()
  let on: [TestPoint; 2] = TestPoint() { p: [line, gnd] }
  mains([line], nominal: 230V, category: cat_ii)
  insulation([line], class: reinforced, edge: true, holes: true)
}
context Default {
  root: Main()
  target: JlcpcbStandard2L
  environment: Environment { pollution: degree_2, altitude: 2000m, material: group_iiia }
}
// --- file: case.pcb.zap
use std::layers::*
board_outline(rect(80mm, 60mm))
place(screw, at: (0mm, 0mm))
place(on, at: [(-20mm, 15mm), (20mm, 15mm)])
let c1 = copper(line, on: top, shape: rect(2mm, 2mm, at: (0mm, 24mm)))
let c2 = copper(line, on: top, shape: rect(2mm, 2mm, at: (20mm, 25mm))) //~ error spacing.clearance
let c3 = copper(line, on: top, shape: rect(2mm, 2mm, at: (6mm, 0mm))) //~ error spacing.clearance
let c4 = copper(line, on: top, shape: rect(2mm, 2mm, at: (-34mm, 0mm)))
let c5 = copper(line, on: top, shape: rect(2mm, 2mm, at: (-37mm, -20mm))) //~ error spacing.clearance
let c6 = copper(gnd, on: bottom, shape: rect(1mm, 2mm, at: (-39mm, -20mm))) //~ error spacing.creepage

// --- case: altitude
// Up to 5000 m the clearance is 1.48 times that of the table: 4.44 mm.
use std::units::*
use std::electrical::*
use std::insulation::*
use std::fab::JlcpcbStandard2L
use std::passive::TestPoint

board Main() {
  net line { voltage: -375V .. 375V }
  net gnd is Return
  let on: [TestPoint; 2] = TestPoint() { p: [line, gnd] }
  mains([line], nominal: 230V, category: cat_ii)
  insulation([line], class: reinforced)
}
context Default {
  root: Main()
  target: JlcpcbStandard2L
  environment: Environment { pollution: degree_2, altitude: 5000m, material: group_i }
}
// --- file: case.pcb.zap
use std::layers::*
board_outline(rect(80mm, 60mm))
place(on, at: [(-20mm, 20mm), (20mm, 20mm)])
let c1 = copper(line, on: top, shape: rect(2mm, 2mm, at: (-20mm, 0mm)))
let c2 = copper(gnd, on: top, shape: rect(2mm, 2mm, at: (-13.56mm, 0mm)))
let c3 = copper(line, on: top, shape: rect(2mm, 2mm, at: (0mm, 0mm)))
let c4 = copper(gnd, on: top, shape: rect(2mm, 2mm, at: (6.43mm, 0mm))) //~ error spacing.clearance

// --- case: unstated
// What the design does not say is a finding.
use std::units::*
use std::electrical::*
use std::insulation::*
use std::fab::JlcpcbStandard2L
use std::passive::{Resistor, TestPoint}

// What the context lacks is said of the board.
board Main() { //~ error spacing.unstated
  net gnd is Return
  net far is Return //~ warning spacing.voltage
  net a { voltage: 48V }
  net b { voltage: 100V } //~ warning spacing.assumed
  net c { voltage: 48V }
  net d //~ warning spacing.voltage
  let t = TestPoint() { p: d }
  let u = TestPoint() { p: gnd }
  let v = TestPoint() { p: far }
  // What their voltages count from is what they hang on with these.
  let w = Resistor(value: 10MΩ) { a: a, b: gnd }
  let x = Resistor(value: 10MΩ) { a: b, b: gnd }
  let y = Resistor(value: 10MΩ) { a: c, b: gnd }
  insulation([a], class: basic, others: [gnd]) //~ error spacing.unstated
  insulation([c], class: basic, others: [gnd], working: 48V, impulse: 90kV) //~ error spacing.unstated
}
context Default {
  root: Main()
  target: JlcpcbStandard2L
}
// --- file: case.pcb.zap
board_outline(rect(40mm, 30mm))
place([t, u, v, w, x, y], at: [(0mm, 0mm), (5mm, 0mm), (10mm, 0mm), (15mm, 0mm), (-5mm, 0mm), (-10mm, 0mm)])

// --- case: unknown
// Where nothing can hurt somebody, only a net that leaves the board is told here; `zap ready` lists the other as well.
use std::units::*
use std::electrical::*
use std::connector::PinHeader
use std::fab::JlcpcbStandard2L
use std::passive::TestPoint

board Main() {
  net gnd is Return
  net v5 { voltage: 5V }
  net inside_
  net out_ //~ info spacing.unknown
  let t = TestPoint() { p: inside_ }
  let j = PinHeader(n: 2, i_rated: 1A) { pin: [gnd, out_] }
}
context Default {
  root: Main()
  target: JlcpcbStandard2L
}
// --- file: case.pcb.zap
board_outline(rect(40mm, 30mm))
place(t, at: (0mm, 0mm))
place(j, at: (10mm, 0mm))
