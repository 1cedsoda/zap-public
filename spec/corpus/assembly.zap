// --- case: ok
// A small board of one side, as the economic service takes it.
use std::units::*
use std::package::*
use std::fab::JlcpcbStandard2L
use std::passive::Resistor

board Main() {
  let r = Resistor(value: 10kΩ, package: Chip(I0402)) { a: nc, b: nc }
}
context Default {
  root: Main()
  target: JlcpcbStandard2L
  quantity: 10
  stages: [fab(Jlcpcb), smt(Jlcpcb)]
}
// --- file: case.pcb.zap
board_outline(rect(40mm, 30mm))
place(r, at: (0mm, 0mm))

// --- case: pitch
// Leads at 0.35 mm and balls at 0.4 mm are for the standard service.
use std::units::*
use std::electrical::Net
use std::fab::JlcpcbStandard2L
use std::package::Package

package Leads(pitch: Length) -> [layout, body] {
  let pads: [Pad; 4] = pad("{index + 1}", shape: rect(0.2mm, 0.8mm), at: (index * pitch, 0mm), mask: 0mm)
}
package Balls(pitch: Length) -> [layout, body] {
  let rows = [(0mm, 0mm), (pitch, 0mm), (0mm, pitch), (pitch, pitch)]
  let pads: [Pad; 4] = pad("{index + 1}", shape: circle(d: 0.28mm), at: rows[index], mask: 0mm)
}
component Part(package: Package) { port a: Net }
board Main() {
  let fine = Part(package: Custom(Leads(pitch: 0.35mm))) { a: nc } //~ error assembly.pitch "are `350µm` apart"
  let coarse = Part(package: Custom(Leads(pitch: 0.4mm))) { a: nc }
  let array = Part(package: Custom(Balls(pitch: 0.4mm))) { a: nc } //~ error assembly.pitch "are `400µm` apart"
}
context Default {
  root: Main()
  target: JlcpcbStandard2L
  stages: [fab(Jlcpcb), smt(Jlcpcb)]
}
// --- file: case.pcb.zap
board_outline(rect(40mm, 30mm))
place(fine, at: (-10mm, 0mm))
place(coarse, at: (0mm, 0mm))
place(array, at: (10mm, 0mm))

// --- case: chip
use std::units::*
use std::package::*
use std::fab::JlcpcbStandard2L
use std::passive::Resistor

board Main() {
  let small = Resistor(value: 10kΩ, package: Chip(I0201)) { a: nc, b: nc } //~ error assembly.chip
  let by_hand = Resistor(value: 10kΩ, package: Chip(I0201)) { a: nc, b: nc }
}
context Default {
  root: Main()
  target: JlcpcbStandard2L
  stages: [fab(Jlcpcb), smt(Jlcpcb, parts: all - [by_hand]), hand(InHouse, parts: [by_hand])]
}
// --- file: case.pcb.zap
board_outline(rect(40mm, 30mm))
place(small, at: (0mm, 0mm))
place(by_hand, at: (5mm, 0mm))

// --- case: sides
// The service is stated: without one, parts on both sides get the standard service.
use std::units::*
use std::package::*
use std::fab::{JlcpcbStandard2L, JlcpcbEconomicAssembly}
use std::passive::Resistor

board Main() {
  let above = Resistor(value: 10kΩ, package: Chip(I0402)) { a: nc, b: nc }
  let below = Resistor(value: 10kΩ, package: Chip(I0402)) { a: nc, b: nc } //~ error assembly.sides "assembles one side"
}
context Default {
  root: Main()
  target: JlcpcbStandard2L
  stages: [
    fab(Jlcpcb), smt(Jlcpcb, parts: [above], service: JlcpcbEconomicAssembly), smt(Jlcpcb, side: bottom, parts: [below]),
  ]
}
// --- file: case.pcb.zap
board_outline(rect(40mm, 30mm))
place(above, at: (0mm, 0mm))
place(below, at: (5mm, 0mm), side: bottom)

// --- case: wrong_side
use std::units::*
use std::package::*
use std::fab::JlcpcbStandard2L
use std::passive::Resistor

board Main() {
  let r = Resistor(value: 10kΩ, package: Chip(I0402)) { a: nc, b: nc } //~ error assembly.sides "its stage assembles the top"
}
context Default {
  root: Main()
  target: JlcpcbStandard2L
  stages: [fab(Jlcpcb), smt(Jlcpcb)]
}
// --- file: case.pcb.zap
board_outline(rect(40mm, 30mm))
place(r, at: (0mm, 0mm), side: bottom)

// --- case: board
// Parts on both sides want the standard service, and that one wants 70 mm and three fiducials on each side.
use std::units::*
use std::package::*
use std::fab::JlcpcbStandard2L
use std::passive::Resistor

board Main() { //~ error assembly.board "at least `70mm`"
  //~^ error assembly.fiducials "standard assembly needs 3"
  let above = Resistor(value: 10kΩ, package: Chip(I0402)) { a: nc, b: nc }
  let below = Resistor(value: 10kΩ, package: Chip(I0402)) { a: nc, b: nc }
}
context Default {
  root: Main()
  target: JlcpcbStandard2L
  stages: [fab(Jlcpcb), smt(Jlcpcb, parts: [above]), smt(Jlcpcb, side: bottom, parts: [below])]
}
// --- file: case.pcb.zap
board_outline(rect(100mm, 60mm))
place(above, at: (0mm, 0mm))
place(below, at: (5mm, 0mm), side: bottom)

// --- case: in_panel
// The same board in a panel of the provider, which has rails and fiducials.
use std::units::*
use std::package::*
use std::fab::JlcpcbStandard2L
use std::passive::Resistor

board Main() {
  let above = Resistor(value: 10kΩ, package: Chip(I0402)) { a: nc, b: nc }
  let below = Resistor(value: 10kΩ, package: Chip(I0402)) { a: nc, b: nc }
}
context Default {
  root: Main()
  target: JlcpcbStandard2L
  stages: [
    fab(Jlcpcb, panel: provider), smt(Jlcpcb, parts: [above]), smt(Jlcpcb, side: bottom, parts: [below]),
  ]
}
// --- file: case.pcb.zap
board_outline(rect(100mm, 60mm))
place(above, at: (0mm, 0mm))
place(below, at: (5mm, 0mm), side: bottom)

// --- case: fiducials
// Two on the top and one too close to the edge are two. A fiducial needs no stage.
use std::units::*
use std::package::*
use std::fab::{JlcpcbStandard2L, JlcpcbStandardAssembly}
use std::mech::Fiducial
use std::passive::Resistor

board Main() { //~ error assembly.fiducials "2 fiducials on the top"
  let r = Resistor(value: 10kΩ, package: Chip(I0402)) { a: nc, b: nc }
  let mark: [Fiducial; 3] = Fiducial()
}
context Default {
  root: Main()
  target: JlcpcbStandard2L
  stages: [fab(Jlcpcb), smt(Jlcpcb, service: JlcpcbStandardAssembly)]
}
// --- file: case.pcb.zap
board_outline(rect(100mm, 80mm))
place(r, at: (0mm, 0mm))
place(mark[0], at: (-45mm, -35mm))
place(mark[1], at: (45mm, -35mm))
place(mark[2], at: (48mm, 35mm))

// --- case: service_limits
// The economic service, which is stated here, takes up to 50 boards of up to 470 by 500 mm; the second is a hint of the first.
use std::units::*
use std::layers::*
use std::package::*
use std::fab::{JlcpcbStandard2L, JlcpcbEconomicAssembly}
use std::passive::Resistor

board Main() { //~ error assembly.board "an order of 100 boards"
  let r = Resistor(value: 10kΩ, package: Chip(I0402)) { a: nc, b: nc }
}
context Default {
  root: Main()
  target: JlcpcbStandard2L
  quantity: 100
  stages: [fab(Jlcpcb), smt(Jlcpcb, service: JlcpcbEconomicAssembly)]
}
// --- file: case.pcb.zap
board_outline(rect(510mm, 100mm))
place(r, at: (0mm, 0mm))

// --- case: thickness
use std::units::*
use std::layers::*
use std::package::*
use std::fab::{FabProfile, JlcpcbStandard2L}
use std::passive::Resistor

let Thick = FabProfile { ..JlcpcbStandard2L, board_thickness: 2.4mm }
board Main() { //~ error assembly.board "thick"
  let r = Resistor(value: 10kΩ, package: Chip(I0402)) { a: nc, b: nc }
}
context Default {
  root: Main()
  target: Thick
  stages: [fab(Jlcpcb), smt(Jlcpcb)]
}
// --- file: case.pcb.zap
board_outline(rect(40mm, 30mm))
stackup_region(Stackup { layers: [copper(), core(name: "FR4", thickness: 2.4mm), copper()] }, area: rect(40mm, 30mm))
place(r, at: (0mm, 0mm))

// --- case: layers
use std::units::*
use std::layers::*
use std::package::*
use std::fab::{FabProfile, JlcpcbStandard2L}
use std::passive::Resistor

let Eight = FabProfile { ..JlcpcbStandard2L, copper_layers: 8 }
board Main() { //~ error assembly.board "8 copper layers"
  let r = Resistor(value: 10kΩ, package: Chip(I0402)) { a: nc, b: nc }
}
context Default {
  root: Main()
  target: Eight
  stages: [fab(Jlcpcb), smt(Jlcpcb)]
}
// --- file: case.pcb.zap
board_outline(rect(40mm, 30mm))
let sheet = prepreg(name: "2116", thickness: 0.12mm)
let inner_core = core(name: "FR4", thickness: 0.25mm)
let eight = Stackup {
  layers: [
    copper(), sheet, copper(), inner_core, copper(), sheet, copper(), inner_core, copper(), sheet, copper(), inner_core,
    copper(), sheet, copper(),
  ],
}
stackup_region(eight, area: rect(40mm, 30mm))
place(r, at: (0mm, 0mm))
// --- case: other_service
// PCBWay takes from five boards on.
use std::units::*
use std::package::*
use std::fab::{PcbwayStandard, JlcpcbEconomicAssembly}
use std::passive::Resistor

board Main() { //~ error assembly.board "an order of 3 boards"
  let r = Resistor(value: 10kΩ, package: Chip(I0402)) { a: nc, b: nc }
}
context Default {
  root: Main()
  target: PcbwayStandard
  quantity: 3
  stages: [fab(Pcbway), smt(Pcbway)]
}
// --- file: case.pcb.zap
board_outline(rect(40mm, 30mm))
place(r, at: (0mm, 0mm))

// --- case: stage_service
use std::units::*
use std::package::*
use std::fab::{PcbwayStandard, JlcpcbEconomicAssembly}
use std::passive::Resistor

board Main() {
  let r = Resistor(value: 10kΩ, package: Chip(I0402)) { a: nc, b: nc }
}
context Default {
  root: Main()
  target: PcbwayStandard
  stages: [fab(Pcbway), smt(Pcbway, service: JlcpcbEconomicAssembly)] //~ error stage.service "a service of `Jlcpcb`"
}

// --- case: spacing
// JLCPCB recommends 1 mm around a QFN, by body and lands.
use std::units::*
use std::electrical::Net
use std::package::*
use std::fab::JlcpcbStandard2L
use std::passive::Resistor

component Ic(package: Package = Qfn { pins: 16, body: 3mm, ep: 1.4mm }) { port a: Net }
board Main() {
  let ic = Ic() { a: nc } //~ warning assembly.spacing "`ic` and `near`"
  let near = Resistor(value: 10kΩ, package: Chip(I0402)) { a: nc, b: nc }
  let far = Resistor(value: 10kΩ, package: Chip(I0402)) { a: nc, b: nc }
}
context Default {
  root: Main()
  target: JlcpcbStandard2L
  stages: [fab(Jlcpcb), smt(Jlcpcb)]
}
// --- file: case.pcb.zap
board_outline(rect(40mm, 30mm))
place(ic, at: (0mm, 0mm))
place(near, at: (0mm, 2.8mm))
place(far, at: (0mm, -5mm))

// --- case: edge
// What reaches over the edge is meant to, and so is what stands flush with it.
use std::units::*
use std::electrical::Net
use std::package::*
use std::fab::JlcpcbStandard2L
use std::passive::Resistor

package Plug() -> [layout, body] {
  pad("1", shape: rect(1mm, 1mm), at: (0mm, 0mm))
  body(cuboid((-2mm, -1mm, 0mm), (4mm, 1mm, 3mm)))
}
component Jack(package: Package = Custom(Plug())) { port a: Net }
board Main() {
  let r = Resistor(value: 10kΩ, package: Chip(I0402)) { a: nc, b: nc } //~ warning assembly.edge
  let j = Jack() { a: nc }
  let flush = Jack() { a: nc }
}
context Default {
  root: Main()
  target: JlcpcbStandard2L
  stages: [fab(Jlcpcb), smt(Jlcpcb)]
}
// --- file: case.pcb.zap
board_outline(rect(40mm, 30mm))
place(r, at: (18.9mm, 5mm))
place(j, at: (17mm, -5mm))
place(flush, at: (15.95mm, -10mm))

// --- case: break_line
// The same place in a panel, and copper 0.3 mm from the edge: enough for a milled edge, not for one that is broken.
use std::units::*
use std::electrical::Net
use std::package::*
use std::fab::JlcpcbStandard2L
use std::passive::Resistor

board Main() {
  net a
  let r = Resistor(value: 10kΩ, package: Chip(I0402)) { a: nc, b: nc } //~ warning assembly.break_line
}
context Default {
  root: Main()
  target: JlcpcbStandard2L
  stages: [fab(Jlcpcb, panel: provider), smt(Jlcpcb)]
}
// --- file: case.pcb.zap
board_outline(rect(40mm, 30mm))
place(r, at: (18.7mm, 5mm))
copper(a, on: top, shape: rect(2mm, 2mm, at: (18.7mm, -5mm))) //~ warning assembly.break_line

// --- case: stencil
use std::units::*
use std::electrical::Net
use std::fab::JlcpcbStandard2L
use std::package::Package

package Dots(d: Length) -> [layout, body] {
  let pads: [Pad; 4] = pad("{index + 1}", shape: circle(d: d), at: (index * 0.8mm, 0mm))
}
component Array(package: Package) { port a: Net }
board Main() {
  let small = Array(package: Custom(Dots(d: 0.25mm))) { a: nc } //~ warning assembly.stencil
  let large = Array(package: Custom(Dots(d: 0.35mm))) { a: nc }
}
context Default {
  root: Main()
  target: JlcpcbStandard2L
  stages: [fab(Jlcpcb), smt(Jlcpcb)]
}
// --- file: case.pcb.zap
board_outline(rect(40mm, 30mm))
place(small, at: (-5mm, 0mm))
place(large, at: (5mm, 0mm))

// --- case: tombstone
// One land in solid copper and the other alone; with spokes the ends are alike enough.
use std::units::*
use std::electrical::Net
use std::package::*
use std::fab::JlcpcbStandard2L
use std::passive::Resistor

board Main() {
  net a
  net b
  let r1 = Resistor(value: 10kΩ, package: Chip(I0402)) { a: a, b: nc } //~ warning assembly.tombstone
  let r2 = Resistor(value: 10kΩ, package: Chip(I0402)) { a: b, b: nc }
}
context Default {
  root: Main()
  target: JlcpcbStandard2L
  stages: [fab(Jlcpcb), smt(Jlcpcb)]
}
// --- file: case.pcb.zap
board_outline(rect(40mm, 30mm))
place(r1, at: (-8mm, 0mm))
place(r2, at: (8mm, 0mm))
zone(a, on: top, area: rect(8mm, 8mm, at: (-8mm, 0mm)), connect: solid)
zone(b, on: top, area: rect(8mm, 8mm, at: (8mm, 0mm)))

// --- case: thermal
// A pin in a plane without spokes, whoever solders it.
use std::units::*
use std::electrical::Net
use std::package::*
use std::fab::JlcpcbStandard2L

component Pin(package: Package = PinHeader { n: 1 }) { port a: Net }
board Main() {
  net a
  net b
  let cold = Pin() { a: a } //~ warning assembly.thermal
  let warm = Pin() { a: b }
}
context Default {
  root: Main()
  target: JlcpcbStandard2L
  stages: [fab(Jlcpcb), hand(InHouse, parts: all)]
}
// --- file: case.pcb.zap
board_outline(rect(60mm, 30mm))
place(cold, at: (-15mm, 0mm))
place(warm, at: (15mm, 0mm))
zone(a, on: bottom, area: rect(20mm, 20mm, at: (-15mm, 0mm)), connect: solid)
zone(b, on: bottom, area: rect(20mm, 20mm, at: (15mm, 0mm)))

// --- case: via_in_pad
// A hole of 0.5 mm in the wide land of a power part takes its solder; filled and capped it takes none.
use std::units::*
use std::electrical::Net
use std::fab::JlcpcbStandard2L
use std::package::Package

package Slug() -> [layout, body] {
  pad("1", shape: rect(3mm, 3mm), at: (0mm, 0mm))
}
component Power(package: Package = Custom(Slug())) { port a: Net }
board Main() {
  net a
  net b
  let open = Power() { a: a } //~ warning assembly.via_in_pad
  let full = Power() { a: b }
}
context Default {
  root: Main()
  target: JlcpcbStandard2L
  stages: [fab(Jlcpcb), smt(Jlcpcb)]
}
// --- file: case.pcb.zap
board_outline(rect(40mm, 30mm))
place(open, at: (-8mm, 0mm))
place(full, at: (8mm, 0mm))
zone(a, on: bottom, area: rect(8mm, 8mm, at: (-8mm, 0mm)))
zone(b, on: bottom, area: rect(8mm, 8mm, at: (8mm, 0mm)))
track([open.a], path: [node("m", at: (-8mm, 0mm)), via("v", at: (-7mm, 0mm), drill: 0.5mm, diameter: 0.8mm)])
track([full.a], path: [node("m", at: (8mm, 0mm)), via("v", at: (9mm, 0mm), drill: 0.5mm, diameter: 0.8mm, fill: capped)])
