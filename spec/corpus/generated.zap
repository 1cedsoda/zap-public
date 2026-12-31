// Copper by rule: spec section 12.4.

// --- case: ok
// Teardrops, a fence, a stitching and a shield, each where there is room.
use std::units::*
use std::electrical::Net
use std::passive::TestPoint

board Main() {
  net gnd
  net rf
  net x
  let g = TestPoint() { p: gnd }
  let r: [TestPoint; 2] = TestPoint() { p: rf }
  let t: [TestPoint; 2] = TestPoint() { p: x }
}
// --- file: case.pcb.zap
board_outline(rect(60mm, 40mm))
place(g, at: (-26mm, 0mm))
place(r, at: [(-20mm, 10mm), (20mm, 10mm)])
place(t, at: [(4mm, 16mm), (4mm, -16mm)])
zone(gnd, on: top, clearance: 0.2mm)
zone(gnd, on: bottom, clearance: 0.2mm)
let feed = track([r[0].p, r[1].p], width: 0.4mm, path: [node(id: "n", at: (0mm, 10mm))])
teardrops(all, style: curved)
via_fence(feed, net: gnd, pitch: 1mm, offset: 1mm)
let area = rect(50mm, 20mm, at: (0mm, -6mm))
stitching(gnd, at: grid(pitch: (3mm, 3mm), extent: area).clip(area - circle(d: 8mm, center: (-15mm, -8mm))), clearance: 0.4mm)
let shield = stitching(gnd, at: along(boundary(rect(57mm, 37mm)), pitch: 2mm), drill: 0.4mm, diameter: 0.8mm)

// --- case: nothing
// No via helps where its net has copper on one layer only.
use std::units::*
use std::electrical::Net
use std::passive::TestPoint

board Main() {
  net gnd
  net rf
  let g = TestPoint() { p: gnd }
  let r: [TestPoint; 2] = TestPoint() { p: rf }
}
// --- file: case.pcb.zap
board_outline(rect(60mm, 40mm))
place(g, at: (-26mm, 0mm))
place(r, at: [(-20mm, 10mm), (20mm, 10mm)])
zone(gnd, on: top)
let feed = track([r[0].p, r[1].p], path: [manual])
via_fence(feed, net: gnd, pitch: 1mm, offset: 1mm) //~ warning route.generated
stitching(gnd, at: grid(pitch: (3mm, 3mm), n: (4, 4))) //~ warning route.generated

// --- case: wrong
use std::units::*
use std::electrical::Net
use std::passive::TestPoint

board Main() {
  net gnd
  net rf
  let g = TestPoint() { p: gnd }
  let r: [TestPoint; 2] = TestPoint() { p: rf }
}
// --- file: case.pcb.zap
board_outline(rect(60mm, 40mm))
place(g, at: (-26mm, 0mm))
place(r, at: [(-20mm, 10mm), (20mm, 10mm)])
zone(gnd, on: top)
zone(gnd, on: bottom)
let feed = track([r[0].p, r[1].p], path: [manual])
teardrops(all, length: 0mm) //~ error layout.generated
let none = via_fence(net: gnd, pitch: 1mm, offset: 1mm) //~ error layout.generated
let dense = via_fence(feed, net: gnd, pitch: 0mm, offset: 1mm) //~ error layout.generated
let half = stitching(gnd, at: grid(pitch: (3mm, 3mm), n: (4, 4)), drill: 0.3mm) //~ error layout.generated
let hollow = stitching(gnd, at: grid(pitch: (3mm, 3mm), n: (4, 4)), drill: 0.3mm, diameter: 0.3mm) //~ error layout.generated
let below = stitching(gnd, at: grid(pitch: (3mm, 3mm), n: (4, 4)), clearance: -1mm) //~ error layout.generated
