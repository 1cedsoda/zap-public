// --- case: dimensions
// Dimensions name what they measure; nothing is laid out by them.
use std::units::*
use std::electrical::Net
use std::passive::Resistor

board Main() {
  port a: Net
  port b: Net
  let r = Resistor(value: 1kΩ) { a: a, b: b }
}
// --- file: case.pcb.zap
let edge = rect(40mm, 30mm, radius: 2mm)
board_outline(edge)
place(r, at: (5mm, 3mm))
let width = dimension((-20mm, -15mm), (20mm, -15mm), along: x, offset: -4mm)
dimension(r, r.a)
dimension(r, r.a, along: y)
angle_dimension(r, r.a, r.b)
let corner = radius_dimension(circle(d: 4mm))
let bow = radius_dimension(arc((2mm, 0mm), (0mm, 2mm), (0mm, 0mm)), toward: 30deg)
let square = diameter_dimension(edge) //~ error type.mismatch
diameter_dimension(r) //~ error type.mismatch
radius_dimension(fits(all)) //~ error layout.dimension
ordinate_dimension(r.b, along: x, from: (-20mm, -15mm))
// --- case: placement
// Poses state only what they name; a collection is placed on a pattern, a submodule as a whole.
use std::units::*
use std::electrical::Net
use std::passive::{Resistor, TestPoint}

module Pair() {
  port a: Net
  port b: Net
  let r1 = Resistor(value: 1kΩ) { a: a, b: b }
  let r2 = Resistor(value: 1kΩ) { a: a, b: b }
}
board Main() {
  port a: Net
  port b: Net
  let r = Resistor(value: 1kΩ) { a: a, b: b }
  let t: [TestPoint; 3] = TestPoint() { p: a }
  let p = Pair() { a: a, b: b }
}
// --- file: case.pcb.zap
place(r, at: (12.5mm, 3mm), rot: 90deg, side: bottom, locked: true)
place(t, at: axis(n: 3, pitch: 2mm))
place(p, at: (20mm, 10mm), rot: 90deg)
place(p.r1, at: (1mm, 0.5mm))
place(p.r2, at: rel(p.r1, (0mm, -2mm)), rot: 180deg)

// --- case: placement_errors
use std::units::*
use std::electrical::Net
use std::passive::TestPoint

board Main() {
  port a: Net
  let t: [TestPoint; 2] = TestPoint() { p: a }
  let u = TestPoint() { p: a }
}
// --- file: case.pcb.zap
place(v, at: (0mm, 0mm)) //~ error name.unresolved
place(u, at: (0mm .. 1mm, 0mm)) //~ error type.not_exact
place(t, at: axis(n: 3, pitch: 2mm)) //~ error type.broadcast_keys
place(a, at: (0mm, 0mm)) //~ error type.mismatch
near(u, t[0], rot: 90deg) //~ error elab.unknown_arg

// --- case: board
// Outline, stackup regions, a bend, keep-outs and keep-ins, a room, colours.
use std::units::*
use std::electrical::Net
use std::layers::*
use std::passive::{Resistor, TestPoint}

module Block() {
  port a: Net
  let t = TestPoint() { p: a }
}
board Main() {
  port gnd: Net
  let b = Block() { a: gnd }
  let r = Resistor(value: 1kΩ) { a: gnd, b: gnd }
}
// --- file: case.pcb.zap
let rigid = rect(40mm, 30mm, at: (20mm, 15mm))
let tail = rect(20mm, 10mm, at: (50mm, 15mm))

board_outline(rigid + tail, radius: 1mm)
let main_layers = stackup_region(RigidFlex6(), area: rigid)
let tail_layers = stackup_region(Flex2(), area: tail, layers: {"L1": "L3", "L2": "L4"},
  stiffeners: [Stiffener { area: rect(5mm, 10mm, at: (57mm, 15mm)), thickness: 0.2mm }])
bend(from: (45mm, 10mm), to: (45mm, 20mm), radius: 2mm, angle: 90deg)
keepout(rect(5mm, 5mm, at: (5mm, 5mm)), on: [top], of: copper)
let screw = keepout(circle(d: 6mm, center: (35mm, 25mm)))
keepin(rect(10mm, 10mm, at: (20mm, 20mm)), height: 3mm)
room(b, area: rect(10mm, 10mm, at: (10mm, 20mm)))
style([gnd], color: "green")

// --- case: fit_outline
use std::units::*
use std::electrical::Net
use std::passive::TestPoint

board Main() {
  port a: Net
  let t = TestPoint() { p: a }
}
// --- file: case.pcb.zap
board_outline(fits(all, margin: 1mm), radius: 2mm)

// --- case: not_the_board
// The outline belongs to the board in force, not to a block on it.
use std::units::*
use std::electrical::Net
use ./cell::Cell

board Main() {
  port a: Net
  let c = Cell() { a: a }
}
// --- file: cell.zap
use std::electrical::Net
use std::passive::TestPoint

module Cell() {
  port a: Net
  let t = TestPoint() { p: a }
}
// --- file: cell.pcb.zap
board_outline(rect(10mm, 10mm)) //~ error layout.no_board

// --- case: two_outlines
use std::units::*
use std::electrical::Net
board Main() { net a }
// --- file: case.pcb.zap
board_outline(rect(10mm, 10mm))
board_outline(rect(12mm, 10mm)) //~ error fact.duplicate

// --- case: copper
// Zones with every option, free copper, routes with and without a profile.
use std::units::*
use std::electrical::Net
use std::layers::*
use std::passive::TestPoint

board Main() {
  port gnd: Net
  port sig: Net
  let t: [TestPoint; 2] = TestPoint() { p: gnd }
  let u: [TestPoint; 2] = TestPoint() { p: sig }
}
// --- file: case.pcb.zap
stackup_region(Jlc04161H_7628, area: rect(40mm, 30mm))
board_outline(rect(40mm, 30mm))
place(t, at: axis(n: 2, pitch: 5mm))
place(u, at: axis(n: 2, pitch: 5mm, origin: (0mm, 5mm)))
let gnd_top = zone(gnd, on: top, clearance: 0.3mm, connect: thermal(spoke: 0.3mm, gap: 0.25mm))
zone(gnd, on: inner(1), connect: solid, priority: 1, islands: keep)
zone(gnd, on: bottom, area: rect(10mm, 10mm) - circle(d: 2mm))
copper(gnd, on: top, shape: rect(1mm, 8mm, at: (15mm, 0mm)))
let line = ImpedanceProfile { single: 50Ω, diff: None, layers: [top], reference: gnd }
route(all, width: 0.2mm, clearance: 0.15mm, vias: [through, micro])
route([sig], on: [top, bottom], profile: line)

// --- case: layers
// Design facts name roles; a role needs a layer in the stackup in force, and part roles stay in packages.
use std::units::*
use std::electrical::Net
use std::layers::*

board Main() { net gnd }
// --- file: case.pcb.zap
board_outline(rect(40mm, 30mm))
stackup_region(Jlc2L, area: rect(40mm, 30mm))
zone(gnd, on: inner(1)) //~ error layer.region
zone(gnd, on: near) //~ error layer.role

// --- case: styles_and_rules
use std::units::*
use std::electrical::Net
use std::layout::*

module Main() {
  net a
}
// --- file: case.pcb.zap
place(a, at: (0mm, 0mm)) //~ error type.mismatch
route([a], width: 0.2V) //~ error units.mismatch
zone(3, on: top) //~ error type.mismatch

// --- case: board_checks
use std::units::*
use std::electrical::Net
use std::layers::*
use std::fab::JlcpcbStandard2L

board Main() {
  net gnd
}
context Default {
  root: Main()
  target: JlcpcbStandard2L
}
// --- file: case.pcb.zap
board_outline(rect(40mm, 30mm))
stackup_region(Jlc2L, area: rect(20mm, 30mm, at: (-10mm, 0mm)))
stackup_region(Jlc04161H_7628, area: rect(20mm, 30mm, at: (10mm, 0mm)), layers: {"L1": "L1", "L4": "L2"}) //~ error fab.stackup
let twice = stackup_region(Jlc2L, area: rect(4mm, 4mm, at: (-10mm, 0mm))) //~ error layout.region_overlap
zone(gnd, on: top) //~ warning board.zone_empty
zone(gnd, on: silk(top)) //~ error layout.layer
keepout(rect(5mm, 5mm), on: [bottom], of: copper)
copper(gnd, on: bottom, shape: rect(1mm, 1mm)) //~ error layout.keepout
let dot = marking(on: silk(top), shape: circle(d: 2mm, center: (12mm, 8mm)))
let edge = marking(on: outline, shape: rect(1mm, 1mm)) //~ error layout.layer
let frame = line(on: silk(bottom), shape: rect(6mm, 4mm).boundary(), width: 0.2mm)
let route = line(on: outline, shape: circle(d: 2mm).boundary()) //~ error layout.layer
let drawn = copper(gnd, on: silk(top), shape: rect(1mm, 1mm)) //~ error layout.layer

// --- case: zones_around_parts
// The area of a zone may follow from where parts lie; without copper left, or where it is not known, it says so.
use std::units::*
use std::electrical::Net
use std::passive::Resistor

board Main() {
  port a: Net
  port b: Net
  port c: Net
  let r = Resistor(value: 1kΩ) { a: a, b: b }
  let s = Resistor(value: 1kΩ) { a: a, b: c }
}
// --- file: case.pcb.zap
board_outline(rect(40mm, 20mm))
place(r, at: (-10mm, 0mm))
place(s, at: (10mm, 0mm))
zone(a, on: top, area: fits([r, s], margin: 1mm))
zone(b, on: bottom, area: fits(all)) //~ warning board.zone_empty
zone(c, on: top, area: s.courtyard, priority: 1)
zone(b, on: top, area: s.courtyard.offset(1mm)) //~ error layout.area
zone(c, on: bottom, area: rect(2mm, 2mm, at: (80mm, 0mm))) //~ warning board.zone_empty
keepout(r.courtyard) //~ error layout.area
// --- case: rooms
// A room is around the parts of its subject, or a stated area, on the sides where they lie.
use std::units::*
use std::electrical::Net
use std::passive::Resistor

module Pair() {
  port a: Net
  port b: Net
  let r1 = Resistor(value: 1kΩ) { a: a, b: b }
  let r2 = Resistor(value: 1kΩ) { a: a, b: b }
}
board Main() {
  port a: Net
  port b: Net
  let p: [Pair; 3] = Pair() { a: a, b: b }
  let r = Resistor(value: 1kΩ) { a: a, b: b }
  let s = Resistor(value: 1kΩ) { a: a, b: b }
}
// --- file: case.pcb.zap
place(p, at: axis(n: 3, pitch: 20mm))
place(p.r1, at: (-4mm, 0mm))
place(p.r2, at: (4mm, 0mm))
place(r, at: (0mm, 0mm))
place(s, at: (20mm, 0mm), side: bottom)
room(p[0]) //~ error layout.room
room(p[1])
room(p[2], area: rect(4mm, 4mm, at: (36mm, 0mm))) //~ error layout.room
inside(s, fits(p[1], margin: 1mm))
inside(r, p[1].courtyard) //~ error layout.relation
