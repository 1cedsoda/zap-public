// --- case: spacing
// The rules of the target over constructed copper. The span is the later of the two facts.
use std::units::*
use std::electrical::Net
use std::fab::JlcpcbStandard2L

board Main() {
  net a
  net b
}
context Default {
  root: Main()
  target: JlcpcbStandard2L
}
// --- file: case.pcb.zap
board_outline(rect(40mm, 30mm))
copper(a, on: top, shape: rect(2mm, 2mm))
copper(b, on: top, shape: rect(2mm, 2mm, at: (2.05mm, 0mm))) //~ error drc.clearance
copper(a, on: bottom, shape: rect(2mm, 2mm))
copper(b, on: bottom, shape: rect(2mm, 2mm, at: (1mm, 0mm))) //~ error drc.short

// --- case: below_target
use std::units::*
use std::electrical::Net
use std::fab::JlcpcbStandard2L
use std::passive::TestPoint

board Main() {
  port a: Net
  let t = TestPoint() { p: a }
}
context Default {
  root: Main()
  target: JlcpcbStandard2L
}
// --- file: case.pcb.zap
board_outline(rect(40mm, 30mm))
route(all, width: 0.05mm) //~ error drc.below_target "the track width stated here is `50µm`"

// --- case: edge
use std::units::*
use std::electrical::Net
use std::fab::JlcpcbStandard2L

board Main() { net a }
context Default {
  root: Main()
  target: JlcpcbStandard2L
}
// --- file: case.pcb.zap
board_outline(rect(40mm, 30mm))
copper(a, on: top, shape: rect(2mm, 2mm, at: (18.9mm, 0mm))) //~ error drc.edge_clearance

// --- case: outside
// One finding for each part or statement, whatever number of pads lies beyond.
use std::package::*
use std::units::*
use std::electrical::Net
use std::fab::JlcpcbStandard2L
use std::passive::Resistor

board Main() {
  net a
  let on = Resistor(value: 10kΩ, package: Chip(I0402)) { a: nc, b: nc }
  let off = Resistor(value: 10kΩ, package: Chip(I0402)) { a: nc, b: nc } //~ error drc.outside "lies outside the board"
  let over = Resistor(value: 10kΩ, package: Chip(I0402)) { a: nc, b: nc } //~ error drc.outside "reaches over the edge"
}
context Default {
  root: Main()
  target: JlcpcbStandard2L
}
// --- file: case.pcb.zap
board_outline(rect(40mm, 30mm))
place(on, at: (0mm, 0mm))
place(off, at: (30mm, 0mm))
place(over, at: (20mm, 0mm))
copper(a, on: top, shape: rect(2mm, 2mm, at: (0mm, 25mm))) //~ error drc.outside

// --- case: waived
use std::units::*
use std::electrical::Net
use std::fab::JlcpcbStandard2L

board Main() {
  net a
  net b
}
context Default {
  root: Main()
  target: JlcpcbStandard2L
}
// --- file: case.pcb.zap
use std::design::waive
board_outline(rect(40mm, 30mm))
copper(a, on: top, shape: rect(2mm, 2mm))
copper(b, on: top, shape: rect(2mm, 2mm, at: (2.05mm, 0mm)))
waive("drc.clearance", within: rect(1mm, 3mm, at: (1mm, 0mm)), min: 0.04mm, because: "spark gap")

// --- case: copper_width
use std::units::*
use std::electrical::Net
use std::fab::JlcpcbStandard2L

board Main() { net a }
context Default {
  root: Main()
  target: JlcpcbStandard2L
}
// --- file: case.pcb.zap
board_outline(rect(40mm, 30mm))
copper(a, on: top, shape: rect(0.05mm, 3mm)) //~ error drc.track_width

// --- case: holes
use std::units::*
use std::electrical::Net
use std::fab::JlcpcbStandard2L
use std::package::Package

package Pins(drill: Length, d: Length, pitch: Length) -> [layout, body] {
  pad("1", shape: circle(d: d), at: (0mm, 0mm), layers: through, drill: drill)
  pad("2", shape: circle(d: d), at: (pitch, 0mm), layers: through, drill: drill)
}
component Post(package: Package) {
  port a: Net
  port b: Net
}
board Main() {
  net a
  net b
  net c
  let tiny = Post(package: Custom(Pins(drill: 0.1mm, d: 1mm, pitch: 5mm))) { a: a, b: nc } //~ error drc.drill
  let thin = Post(package: Custom(Pins(drill: 0.8mm, d: 1mm, pitch: 5mm))) { a: b, b: nc } //~ error drc.annular_ring
  let close = Post(package: Custom(Pins(drill: 0.6mm, d: 1mm, pitch: 0.9mm))) { a: c, b: c } //~ error drc.hole_to_hole
}
context Default {
  root: Main()
  target: JlcpcbStandard2L
}
// --- file: case.pcb.zap
board_outline(rect(40mm, 30mm))
place(tiny, at: (-15mm, 0mm))
place(thin, at: (0mm, 0mm))
place(close, at: (15mm, 0mm))

// --- case: hole_clearance
// A fab says how far copper stays from a hole without copper: tracks, vias, areas and the pads of other parts. Where the
// maker of a part draws its own pads closer to its pegs, it is only said.
use std::units::*
use std::electrical::Net
use std::fab::JlcpcbStandard2L
use std::package::Package

/// A pin, and a peg whose hole is `gap` from the copper of the pin.
package Pegged(gap: Length) -> [layout, body] {
  pad("1", shape: circle(d: 1.2mm), at: (0mm, 0mm), layers: through, drill: 0.5mm)
  pad("", shape: circle(d: 1mm), at: (1.1mm + gap, 0mm), layers: through, drill: 1mm, plated: false, mask: 0mm)
}
package OnePin() -> [layout, body] {
  pad("1", shape: circle(d: 1.2mm), at: (0mm, 0mm), layers: through, drill: 0.5mm)
}
component Jack(package: Package) { port a: Net }
board Main() {
  net a
  net b
  net c
  net d
  net e
  let own = Jack(package: Custom(Pegged(gap: 0.15mm))) { a: a } //~ info drc.hole_clearance "the holes without copper of `own`"
  let peg: [Jack; 2] = Jack(package: Custom(Pegged(gap: 8.9mm))) { a: b }
  let pin = Jack(package: Custom(OnePin())) { a: c } //~ error drc.hole_clearance "pad 1 of `pin`"
  let t: [Jack; 2] = Jack(package: Custom(OnePin())) { a: d }
  let v: [Jack; 2] = Jack(package: Custom(OnePin())) { a: e }
}
context Default {
  root: Main()
  target: JlcpcbStandard2L
}
// --- file: case.pcb.zap
board_outline(rect(40mm, 30mm))
place(own, at: (-15mm, -10mm))
// Their holes are at the origin and 10 mm to the right of it, 0.5 mm in radius.
place(peg, at: [(0mm, -10mm), (10mm, -10mm)], rot: 90deg)
place(pin, at: (11.25mm, 0mm))
place(t, at: [(-5mm, -0.75mm), (5mm, -0.75mm)])
place(v, at: [(-5mm, 1.15mm), (5mm, 1.15mm)])
let power = track([peg[0].a, peg[1].a], width: 0.2mm, path: [manual])
let near = track([t[0].a, t[1].a], width: 0.2mm, path: [manual]) //~ error drc.hole_clearance "a track (net `d`)"
let past = track([v[0].a, v[1].a], width: 0.2mm, path: [ //~ error drc.hole_clearance "a via (net `e`)"
  manual, via(id: "m", at: (0mm, 1.15mm), drill: 0.3mm, diameter: 1mm), manual,
])
// --- case: mask_and_silk
use std::units::*
use std::electrical::Net
use std::fab::JlcpcbStandard2L
use std::package::Package

package Tight() -> [layout, body] {
  pad("1", shape: rect(1mm, 1mm), at: (0mm, 0mm))
  pad("2", shape: rect(1mm, 1mm), at: (1.15mm, 0mm))
}
component Chip(package: Package = Custom(Tight())) {
  port a: Net
  port b: Net
}
board Main() {
  net a
  net b
  let u = Chip() { a: a, b: b } //~ warning drc.mask_sliver
}
context Default {
  root: Main()
  target: JlcpcbStandard2L
}
// --- file: case.pcb.zap
board_outline(rect(40mm, 30mm))
place(u, at: (0mm, 0mm))
let fine = marking(silk(top), shape: rect(0.1mm, 3mm, at: (10mm, 0mm))) //~ warning drc.silk_width
let over = marking(silk(top), shape: rect(1mm, 1mm)) //~ warning drc.silk_over_pad

// --- case: gaps_of_one_net
use std::units::*
use std::electrical::Net
use std::fab::JlcpcbStandard2L
use std::package::Package

package Pair(gap: Length) -> [layout, body] {
  pad("1", shape: rect(1mm, 1mm), at: (0mm, 0mm))
  pad("2", shape: rect(1mm, 1mm), at: (1mm + gap, 0mm))
}
component Chip(package: Package) {
  port a: Net
  port b: Net
}
board Main() {
  net gnd
  net vcc
  // Without pads, so that no piece of them is an island.
  net plane
  // The openings are 0.05 mm larger than the pads on every side.
  let near = Chip(package: Custom(Pair(gap: 0.15mm))) { a: gnd, b: gnd } //~ warning drc.mask_sliver
  let apart = Chip(package: Custom(Pair(gap: 0.25mm))) { a: vcc, b: vcc }
}
context Default {
  root: Main()
  target: JlcpcbStandard2L
}
// --- file: case.pcb.zap
board_outline(rect(60mm, 40mm))
place(near, at: (-20mm, 10mm))
place(apart, at: (-10mm, 10mm))
track([near.a, near.b])
track([apart.a, apart.b])
// A slot from one side of the area to the other, too narrow and wide enough.
let split = copper(plane, on: top, shape: rect(6mm, 3mm, at: (5mm, 10mm)) - rect(0.05mm, 4mm, at: (5mm, 10mm))) //~ warning drc.copper_gap
let kept = copper(plane, on: top, shape: rect(6mm, 3mm, at: (15mm, 10mm)) - rect(0.1mm, 4mm, at: (15mm, 10mm)))
// Two areas of one net beside each other, each on a pad of `apart`.
let left = copper(vcc, on: top, shape: rect(3.1mm, 2.6mm, at: (-10.95mm, 8.3mm)))
let right = copper(vcc, on: top, shape: rect(3mm, 2.6mm, at: (-7.84mm, 8.3mm))) //~ warning drc.copper_gap
// Slots that end in the copper: a long one, and a nick.
let slotted = copper(plane, on: top, shape: rect(4mm, 4mm, at: (15mm, 0mm)) - rect(0.05mm, 4mm, at: (15mm, 1mm))) //~ warning drc.copper_gap
let nicked = copper(plane, on: top, shape: rect(4mm, 4mm, at: (22mm, 0mm)) - rect(0.05mm, 0.4mm, at: (22mm, 2mm)))
let ring = marking(silk(top), shape: circle(d: 1mm, center: (-10mm, -10mm)) - circle(d: 0.08mm, center: (-10mm, -10mm))) //~ warning drc.silk_gap
let halves = marking(silk(top), shape: rect(2mm, 1mm, at: (0mm, -10mm)) - rect(0.05mm, 2mm, at: (0mm, -10mm))) //~ warning drc.silk_gap
let open = marking(silk(top), shape: rect(2mm, 1mm, at: (10mm, -10mm)) - rect(0.1mm, 2mm, at: (10mm, -10mm)))
let window = marking(mask(top), shape: rect(2mm, 1mm, at: (20mm, -10mm)) - rect(0.05mm, 2mm, at: (20mm, -10mm))) //~ warning drc.mask_sliver
// --- case: courtyards
use std::units::*
use std::fab::JlcpcbStandard2L
use std::package::Package

package Yard() -> [layout, body] {
  marking(courtyard(near), shape: rect(4mm, 4mm))
}
component Block(package: Package = Custom(Yard())) {}
board Main() {
  let a = Block()
  let b = Block() //~ error drc.courtyard_overlap
  let c = Block()
  // A solver sets it beside `b`, and rounding takes a nanometer.
  let d = Block()
}
context Default {
  root: Main()
  target: JlcpcbStandard2L
}
// --- file: case.pcb.zap
board_outline(rect(40mm, 30mm))
place(a, at: (0mm, 0mm))
place(b, at: (3mm, 0mm))
place(c, at: (3mm, 0mm), side: bottom)
place(d, at: (6.999999mm, 0mm))

// --- case: connections
// Pins without copper between them, a track that ends in the open, a via that joins one layer only.
use std::units::*
use std::electrical::Net
use std::fab::JlcpcbStandard2L
use std::package::Package

package Dot() -> [layout, body] {
  pad("1", shape: circle(d: 1mm), at: (0mm, 0mm))
}
component Spot(package: Package = Custom(Dot())) { port p: Net }
board Main() {
  net a //~ warning drc.unrouted
  net b
  let t: [Spot; 2] = Spot() { p: a }
  let u: [Spot; 2] = Spot() { p: b }
}
context Default {
  root: Main()
  target: JlcpcbStandard2L
}
// --- file: case.pcb.zap
board_outline(rect(40mm, 30mm))
place(t, at: [(-10mm, 0mm), (10mm, 0mm)])
place(u, at: [(-10mm, 8mm), (10mm, 8mm)])
let stub = track([t[0].p, (-5mm, 0mm)], width: 0.3mm, path: [node(id: "n", at: (-7mm, 0mm))]) //~ warning drc.dangling
let flat = track([u[0].p, u[1].p], width: 0.3mm, path: [via(id: "v", at: (0mm, 8mm), span: (top, top))]) //~ error drc.via

// --- case: copper_only
// Copper alone joins pads: those of one pin are apart without it, also if the net goes on at each of them.
use std::units::*
use std::electrical::Net
use std::fab::JlcpcbStandard2L
use std::package::{Package, PadId}

package Row() -> [layout, body] {
  let pads: [Pad; 3] = pad("{index + 1}", shape: circle(d: 1mm), at: (index * 5mm, 0mm))
}
component Chip(package: Package = Custom(Row()), pads: {Pin: PadId} = {supply: [1, 2], gnd: 3}) {
  port supply: Net
  port gnd: Net
}
component Shell(
  package: Package = Custom(Row()), pads: {Pin: PadId} = {supply: [1, 2], gnd: 3},
  joined: {Pin: Bool} = {supply: true},
) {
  port supply: Net
  port gnd: Net
}
board Main() {
  net a //~ warning drc.unrouted
  net b
  net ground //~ warning drc.unrouted
  let chip = Chip() { supply: a, gnd: ground }
  let shell = Shell() { supply: b, gnd: ground }
}
context Default {
  root: Main()
  target: JlcpcbStandard2L
}
// --- file: case.pcb.zap
board_outline(rect(40mm, 30mm))
place(chip, at: (-10mm, 0mm))
place(shell, at: (-10mm, 8mm))

// --- case: pour_in_pieces
// A track cuts a pour in two: each half holds a pad of the net, so the net is open. The area on the other side holds none.
use std::units::*
use std::electrical::Net
use std::fab::JlcpcbStandard2L
use std::package::Package

package Dot() -> [layout, body] {
  pad("1", shape: circle(d: 1mm), at: (0mm, 0mm))
}
component Spot(package: Package = Custom(Dot())) { port p: Net }
board Main() {
  net gnd //~ warning drc.unrouted
  net cut
  let g: [Spot; 2] = Spot() { p: gnd }
  let c: [Spot; 2] = Spot() { p: cut }
}
context Default {
  root: Main()
  target: JlcpcbStandard2L
}
// --- file: case.pcb.zap
board_outline(rect(40mm, 30mm))
place(g, at: [(-10mm, 0mm), (10mm, 0mm)])
place(c, at: [(0mm, -13mm), (0mm, 13mm)])
let wall = track([c[0].p, c[1].p], width: 0.3mm)
zone(gnd, on: top, area: rect(36mm, 24mm))
copper(gnd, on: bottom, shape: rect(3mm, 3mm)) //~ warning drc.island

// --- case: rail_through_a_part
// The rail comes in at one pad of the chip and goes on at another: the last part has no supply. The pad under the chip has
// no via to the ground on the other side.
use std::units::*
use std::electrical::Net
use std::fab::JlcpcbStandard2L
use std::package::{Package, PadId}

package Dot() -> [layout, body] {
  pad("1", shape: circle(d: 1mm), at: (0mm, 0mm), layers: through, drill: 0.5mm)
}
package Exposed() -> [layout, body] {
  pad("1", shape: circle(d: 1mm), at: (-4mm, 0mm))
  pad("2", shape: circle(d: 1mm), at: (4mm, 0mm))
  pad("3", shape: rect(3mm, 3mm), at: (0mm, 0mm))
}
component Spot(package: Package = Custom(Dot())) { port p: Net }
component Chip(package: Package = Custom(Exposed()), pads: {Pin: PadId} = {supply: [1, 2], gnd: 3}) {
  port supply: Net
  port gnd: Net
}
board Main() {
  net rail //~ warning drc.unrouted
  net gnd //~ warning drc.unrouted
  let chip = Chip() { supply: rail, gnd: gnd }
  let source = Spot() { p: rail }
  let load = Spot() { p: rail }
  let ground = Spot() { p: gnd }
}
context Default {
  root: Main()
  target: JlcpcbStandard2L
}
// --- file: case.pcb.zap
board_outline(rect(40mm, 30mm))
place(chip, at: (0mm, 0mm))
place(source, at: (-12mm, 0mm))
place(load, at: (12mm, 0mm))
place(ground, at: (0mm, 10mm))
let before = track([source.p, chip.supply], width: 0.5mm)
let behind = track([load.p, chip.supply], width: 0.5mm)
zone(gnd, on: bottom)
