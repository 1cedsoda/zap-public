// --- case: rigid_flex
// A board owns its stackups: an enum in its header names them, a context selects one. The tail continues the two layers
// on the flexible core; it is bent when it is installed, and a fold state holds another position.
use std::units::*
use std::electrical::Net
use std::fab::MulticbRigidFlex
use std::layers::*
use std::passive::TestPoint

enum MainStack { RigidFlex, Rigid }

board Main(stack: MainStack = Rigid) {
  let main_stack = match stack { RigidFlex => RigidFlex6(), Rigid => Hdi6() }
  port a: Net
  let t: [TestPoint; 2] = TestPoint() { p: a }
}
context Default {
  root: Main(stack: RigidFlex)
  target: MulticbRigidFlex
}
// --- file: case.pcb.zap
let main = rect(40mm, 20mm, at: (20mm, 10mm))
let tail = rect(30mm, 10mm, at: (55mm, 10mm))
board_outline(main + tail)
stackup_region(main_stack, area: main)
let flex = stackup_region(
  Flex2(), area: tail, layers: {"L1": "L3", "L2": "L4"},
  stiffeners: [Stiffener { area: rect(8mm, 10mm, at: (66mm, 10mm)), thickness: 0.3mm }],
)
let elbow = bend(from: (50mm, 5mm), to: (50mm, 15mm), radius: 2mm, angle: 90deg)
fold_state("half", angles: {"elbow": 45deg})
place(t[0], at: (30mm, 10mm))
place(t[1], at: (65mm, 10mm))
let down = track([t[0].p, t[1].p], path: [
  via(id: "in", at: (36mm, 10mm), span: (top, inner(2))), node(id: "far", at: (60mm, 10mm)),
])

// --- case: wrong_stackups
// What no fab could make is an error at the region.
use std::units::*
use std::layers::*

board Main() {}
// --- file: case.pcb.zap
let bare = Stackup { layers: [copper(), copper()] }
stackup_region(Jlc04161H_7628, area: rect(20mm, 20mm))
stackup_region(bare, area: rect(20mm, 20mm, at: (30mm, 0mm)), layers: {"L1": "L1", "L2": "L4"}) //~ error stack.lamination
let on_fr4 = stackup_region(Flex2(), area: rect(20mm, 20mm, at: (0mm, 30mm)), layers: {"L1": "L2", "L2": "L3"}) //~ warning stack.flex_core
let crossed = stackup_region(Flex2(), area: rect(20mm, 20mm, at: (0mm, -30mm)), layers: {"L1": "L3", "L2": "L2"}) //~ error stack.layer_map
let by_role = stackup_region(Flex2(), area: rect(20mm, 20mm, at: (-30mm, 0mm)), layers: {"L1": "L3", "L2": "top"}) //~ error stack.layer_map

// --- case: wrong_bends
use std::units::*
use std::layers::*

board Main() {}
// --- file: case.pcb.zap
let main = rect(40mm, 20mm, at: (20mm, 10mm))
let tail = rect(60mm, 10mm, at: (70mm, 10mm))
board_outline(main + tail)
stackup_region(RigidFlex6(), area: main)
let flex = stackup_region(
  Flex2(), area: tail, layers: {"L1": "L3", "L2": "L4"},
  stiffeners: [Stiffener { area: rect(8mm, 10mm, at: (90mm, 10mm)), thickness: 0.3mm }],
)
bend(from: (20mm, 0mm), to: (20mm, 20mm), radius: 2mm, angle: 90deg) //~ error bend.region
bend(from: (60mm, 5mm), to: (60mm, 15mm), radius: 2mm, angle: 200deg) //~ error bend.radius
bend(from: (90mm, 5mm), to: (90mm, 15mm), radius: 2mm, angle: 90deg) //~ error bend.keepout
fold_state("closed", angles: {"lid": 90deg}) //~ error bend.unknown

// --- case: a_ring_cannot_fold
use std::units::*
use std::layers::*

board Main() {}
// --- file: case.pcb.zap
let ring = rect(50mm, 50mm) - rect(30mm, 30mm)
board_outline(ring)
stackup_region(Flex2(), area: ring)
bend(from: (-25mm, 0mm), to: (-15mm, 0mm), radius: 2mm, angle: 90deg)
bend(from: (15mm, 0mm), to: (25mm, 0mm), radius: 2mm, angle: 90deg) //~ error bend.cycle

// --- case: vias
// Each kind of via against the lamination of the stackup and the process of the target.
use std::units::*
use std::electrical::Net
use std::fab::MulticbRigidFlex
use std::layers::*
use std::package::*
use std::passive::Resistor

board Main() {
  port a: [Net; 9]
  let l: [Resistor; 9] = Resistor(value: 1kΩ, package: Chip(I0402)) { a: a, b: nc }
  let r: [Resistor; 9] = Resistor(value: 1kΩ, package: Chip(I0402)) { a: a, b: nc }
}
context Default {
  root: Main()
  target: MulticbRigidFlex
}
// --- file: case.pcb.zap
board_outline(rect(40mm, 70mm))
stackup_region(Hdi6(), area: rect(40mm, 70mm))
place(l, at: along(segment((-10mm, 24mm), (-10mm, -24mm)), n: 9))
place(r, at: along(segment((10mm, 24mm), (10mm, -24mm)), n: 9))
// A microvia, a buried via and a microvia beside each other join the outer layers.
let t0 = track([l[0].a, r[0].a], path: [
  auto(), via(id: "m", at: (-4mm, 24mm), span: (top, inner(1)), kind: micro), node(id: "n", at: (-2mm, 24mm)),
  via(id: "b", at: (0mm, 24mm), span: (inner(1), inner(4)), kind: buried), node(id: "o", at: (2mm, 24mm)),
  via(id: "u", at: (4mm, 24mm), span: (inner(4), bottom), kind: micro), node(id: "p", at: (6mm, 24mm)), auto(),
])
let t1 = track([l[1].a, r[1].a], path: [ //~ error via.kind
  auto(), via(id: "v", at: (0mm, 18mm), span: (top, inner(1)), kind: buried), node(id: "n", at: (4mm, 18mm)), auto(),
])
let t2 = track([l[2].a, r[2].a], path: [ //~ error via.span
  auto(), via(id: "v", at: (0mm, 12mm), span: (top, inner(2)), kind: micro), node(id: "n", at: (4mm, 12mm)), auto(),
])
let t3 = track([l[3].a, r[3].a], path: [ //~ error via.drill
  //~^ error via.aspect
  auto(), via(id: "v", at: (0mm, 6mm), diameter: 0.3mm, drill: 0.1mm), node(id: "n", at: (4mm, 6mm)), auto(),
])
let t4 = track([l[4].a, r[4].a], path: [ //~ error via.ring
  auto(), via(id: "v", at: (0mm, 0mm), span: (top, inner(1)), kind: micro, diameter: 0.2mm, drill: 0.1mm), node(id: "n", at: (4mm, 0mm)), auto(),
])
let t5 = track([l[5].a, r[5].a], path: [ //~ error via.in_pad
  via(id: "v", at: rel(l[5].a, (0mm, 0mm)), span: (top, inner(1)), kind: micro), node(id: "n", at: (4mm, -6mm)), auto(),
])
let t6 = track([l[6].a, r[6].a], path: [ //~ error via.backdrill
  auto(), via(id: "v", at: (0mm, -12mm), span: (top, inner(4)), backdrill: [Backdrill { to: inner(4), stub: 0.01mm }]), node(id: "n", at: (4mm, -12mm)), auto(),
])
let t7 = track([l[7].a, r[7].a], path: [ //~ error via.stacking
  auto(), via(id: "m", at: (0mm, -18mm), span: (top, inner(1)), kind: micro),
  via(id: "b", at: (0mm, -18mm), span: (inner(1), inner(4)), kind: buried), node(id: "n", at: (4mm, -18mm)), auto(),
])
let t8 = track([l[8].a, r[8].a], path: [ //~ error via.spacing
  auto(), via(id: "v", at: (0mm, -24mm)), via(id: "w", at: (0.25mm, -24mm)), node(id: "n", at: (4mm, -24mm)), auto(),
])


// --- case: flex_limits
// How tight the fab lets the tail bend, what it glues under it, and what has to stay out of the bend.
use std::units::*
use std::electrical::Net
use std::fab::MulticbRigidFlex
use std::layers::*
use std::package::*
use std::passive::Resistor

board Main() {
  port a: Net
  let l = Resistor(value: 1kΩ, package: Chip(I0402)) { a: a, b: nc }
  let r = Resistor(value: 1kΩ, package: Chip(I0402)) { a: a, b: nc } //~ error bend.keepout
}
context Default {
  root: Main()
  target: MulticbRigidFlex
}
// --- file: case.pcb.zap
let main = rect(40mm, 20mm, at: (20mm, 10mm))
let tail = rect(60mm, 10mm, at: (70mm, 10mm))
board_outline(main + tail)
stackup_region(RigidFlex6(), area: main)
let flex = stackup_region( //~ error fab.stiffener
  Flex2(), area: tail, layers: {"L1": "L3", "L2": "L4"},
  stiffeners: [Stiffener { area: rect(8mm, 10mm, at: (96mm, 10mm)), thickness: 5mm }],
)
bend(from: (60mm, 5mm), to: (60mm, 15mm), radius: 0.5mm, angle: 90deg) //~ error bend.radius
bend(from: (80mm, 5mm), to: (80mm, 15mm), radius: 2mm, angle: 90deg)
place(l, at: (70mm, 10mm))
place(r, at: (80mm, 10mm))
route(a)
