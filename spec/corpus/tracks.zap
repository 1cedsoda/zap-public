// --- case: ok
// Every item of a path. Items are members of the track by their id; another track ends on a junction.
use std::units::*
use std::electrical::Net
use std::layers::*
use std::passive::TestPoint

board Main() {
  port a: Net
  let t: [TestPoint; 5] = TestPoint() { p: a }
}
// --- file: case.pcb.zap
board_outline(rect(60mm, 40mm))
stackup_region(Jlc04161H_7628, area: rect(60mm, 40mm))
place(t, at: axis(n: 5, pitch: 10mm, origin: (-20mm, 0mm)))
let chain = track([t[0].p, t[1].p, t[2].p], width: 0.5mm)
let main = track([t[2].p, t[3].p], width: 0.3mm, clearance: 0.2mm, on: top, path: [
  node(id: "n1", at: (2mm, 4mm)),
  node(id: "neck", at: (4mm, 4mm), width: 0.2mm),
  auto(layer: inner(1), width: 0.25mm),
  via(id: "v1", at: (6mm, 4mm), span: (inner(1), top)),
  guided([node(id: "w1", at: (7mm, 3mm))]),
  junction(id: "tap", at: (8mm, 2mm)),
])
let branch = track([main.tap, t[4].p], path: [via(id: "v2", at: (12mm, 5mm), span: (top, inner(1)), kind: blind), auto()])

// --- case: shapes
// A track is a wire and a shape: a slot is cut out of it. Other copper is not made from its shape, which comes later.
use std::units::*
use std::electrical::Net
use std::passive::TestPoint

board Main() {
  port sw: Net
  let t: [TestPoint; 2] = TestPoint() { p: sw }
}
// --- file: case.pcb.zap
place(t, at: axis(n: 2, pitch: 10mm))
let wide = track([t[0].p, t[1].p], width: 2mm, path: [node(id: "n", at: (5mm, 0mm))],
  cut: slot(from: (5mm, 1mm), to: (5mm, 0mm), width: 0.3mm))
copper(sw, on: top, shape: wide.shape & rect(2mm, 4mm, at: (8mm, 0mm)) + circle(d: 3mm, center: (8mm, 0mm))) //~ error layout.area

// --- case: hand_routed
// A straight track, one that stops at a via of its own size, one that goes on from there and a stub that joins nothing else.
use std::units::*
use std::electrical::Net
use std::layers::*
use std::passive::TestPoint

board Main() {
  port a: Net
  let t: [TestPoint; 3] = TestPoint() { p: a }
}
// --- file: case.pcb.zap
place(t, at: axis(n: 3, pitch: 10mm))
let straight_on = track([t[0].p, t[1].p], width: 0.3mm, path: [manual])
let down = track([t[1].p], width: 0.3mm, path: [
  node(id: "n1", at: (10mm, 5mm)),
  via(id: "v1", at: (15mm, 5mm), drill: 0.2mm, diameter: 0.45mm),
])
let onward = track([down.v1, t[2].p], width: 0.3mm, on: bottom, path: [node(id: "n1", at: (20mm, 5mm)), via(id: "v2", at: (20mm, 3mm))])
let stub = track([], width: 0.3mm, path: [node(id: "n1", at: (0mm, 5mm)), node(id: "n2", at: (0mm, 8mm))])

// --- case: open_ends
// Where an end is left out, the item there says where it is.
use std::units::*
use std::electrical::Net
use std::passive::TestPoint

board Main() {
  port a: Net
  let t: [TestPoint; 3] = TestPoint() { p: a }
}
// --- file: case.pcb.zap
place(t, at: axis(n: 3, pitch: 10mm))
let nowhere = track([t[0].p], path: [node(id: "n1", at: (1mm, 1mm)), auto()]) //~ error layout.track_path
let one = track([t[1].p], path: [manual]) //~ error layout.track_path
let three = track([t[0].p, t[1].p, t[2].p], path: [manual]) //~ error layout.track_path
let half = track([t[0].p], path: [via(id: "v1", at: (1mm, 1mm), drill: 0.2mm)]) //~ error layout.track_path

// --- case: missing_node
// A reference to an item that is gone is never attached to something else.
use std::units::*
use std::electrical::Net
use std::passive::TestPoint

board Main() {
  port a: Net
  let t: [TestPoint; 3] = TestPoint() { p: a }
}
// --- file: case.pcb.zap
let main = track([t[0].p, t[1].p], path: [node(id: "n1", at: (1mm, 1mm))])
let branch = track([main.n2, t[2].p]) //~ error node.missing

// --- case: on_a_net
// An end that is a net gives the track its net: a via that joins two pours, and copper that joins nothing yet.
use std::units::*
use std::electrical::Net
use std::layers::*
use std::passive::TestPoint

board Main() {
  net gnd
  net b
  let t: [TestPoint; 2] = TestPoint() { p: gnd }
  let u: [TestPoint; 2] = TestPoint() { p: b }
}
// --- file: case.pcb.zap
let edge = rect(40mm, 20mm)
board_outline(edge)
place(t, at: axis(n: 2, pitch: 20mm, origin: (0mm, 4mm)))
place(u, at: axis(n: 2, pitch: 20mm, origin: (0mm, -4mm)))
let upper = zone(gnd, on: top)
let lower = zone(gnd, on: bottom)
let stitch = track([gnd], path: [via(id: "v", at: (0mm, 0mm))])
let wire = track([u[0].p, u[1].p], width: 0.3mm, path: [manual])
let wrong = track([b, t[0].p], path: [node(id: "n", at: (0mm, 1mm))]) //~ error layout.track_net
let nothing = track([gnd], path: [node(id: "n", at: (0mm, 1mm))]) //~ error layout.track_path

// --- case: path_rules
use std::units::*
use std::electrical::Net
use std::passive::TestPoint

board Main() {
  port a: Net
  port b: Net
  let t: [TestPoint; 3] = TestPoint() { p: a }
  let u = TestPoint() { p: b }
}
// --- file: case.pcb.zap
track([t[0].p, t[1].p, t[2].p], path: [auto()]) //~ error layout.track_path
let one = track([t[0].p]) //~ error layout.track_path
let twice = track([t[0].p, t[1].p], path: [node(id: "n", at: (1mm, 0mm)), node(id: "n", at: (2mm, 0mm))]) //~ error collection.duplicate_key
let short = track([t[0].p, u.p]) //~ error layout.track_net
let floating = track([t[0].p, t[2].p], path: [node(id: "n")]) //~ error layout.track_path

// --- case: no_way
// A pad fenced in on both layers cannot be reached; the connection stays open and is reported.
use std::units::*
use std::electrical::Net
use std::package::Package

package Dot() -> [layout, body] {
  pad("1", shape: circle(d: 1mm), at: (0mm, 0mm))
}
component Spot(package: Package = Custom(Dot())) { port p: Net }
board Main() {
  net a
  let t: [Spot; 2] = Spot() { p: a }
}
// --- file: case.pcb.zap
board_outline(rect(40mm, 30mm))
place(t, at: [(-10mm, 0mm), (10mm, 0mm)])
keepout(outline(circle(d: 6mm, center: (10mm, 0mm)), width: 1mm), on: [top, bottom], of: copper)
route(all) //~ warning route.unrouted

// --- case: tune
// Lobes make a track as long as asked; what does not fit, or cannot, is said.
use std::units::*
use std::electrical::Net
use std::passive::TestPoint

board Main() {
  port a: Net
  port b: Net
  let t: [TestPoint; 2] = TestPoint() { p: a }
  let u: [TestPoint; 2] = TestPoint() { p: b }
}
// --- file: case.pcb.zap
board_outline(rect(60mm, 20mm))
place(t, at: [(-20mm, 4mm), (20mm, 4mm)])
place(u, at: [(-20mm, -6mm), (20mm, -6mm)])
let one = track([t[0].p, t[1].p], width: 0.2mm, path: [node(id: "n1", at: (-10mm, 4mm)), node(id: "n2", at: (10mm, 4mm))])
let two = track([u[0].p, u[1].p], width: 0.2mm, path: [manual])
tune(one, to: 50mm ± 0.1mm, style: trombone(amplitude: 2mm), between: (one.n1, one.n2))
tune(two, to: 30mm) //~ warning route.tune
let itself = tune(two, two) //~ error layout.tune
let elsewhere = tune(two, to: 41mm, between: (one.n1, one.n2)) //~ error layout.tune
