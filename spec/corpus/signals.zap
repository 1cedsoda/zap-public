// --- case: lengths
// A byte lane of 40 mm. `dq1` makes a detour of 4 mm instead of 2.4 mm, `dq2` changes the layer twice through 1.55 mm,
// and the clock runs 19.545 mm on each side of its series resistor.
use std::units::*
use std::electrical::*
use std::fab::JlcpcbStandard4L
use std::package::chip::*
use std::passive::{Resistor, TestPoint}

board Main() {
  net gnd is Return
  net dqs { rise_time: 0.3ns }
  net dq0 { rise_time: 0.3ns }
  net dq1 { rise_time: 0.3ns }
  net dq2 { rise_time: 0.3ns }
  net ck
  net ck_far
  let tg = TestPoint() { p: gnd }
  let us = TestPoint() { p: dqs }
  let ms = TestPoint() { p: dqs }
  let u: [TestPoint; 3] = TestPoint() { p: [dq0, dq1, dq2] }
  let m: [TestPoint; 3] = TestPoint() { p: [dq0, dq1, dq2] }
  let uc = TestPoint() { p: ck }
  let mc = TestPoint() { p: ck_far }
  let r = Resistor(value: 33Ω, package: Chip(I0402)) { a: ck, b: ck_far }
}
context Default {
  root: Main()
  target: JlcpcbStandard4L
}
// --- file: case.pcb.zap
use std::layers::*
use std::si::*

board_outline(rect(60mm, 40mm))
stackup_region(Jlc04161H_7628, area: rect(60mm, 40mm))
place(tg, at: (-14mm, 16mm))
place(us, at: (-20mm, 0mm))
place(ms, at: (20mm, 0mm))
place(u[0], at: (-20mm, 3mm))
place(m[0], at: (20mm, 3mm))
place(u[1], at: (-20mm, 6mm))
place(m[1], at: (20mm, 6mm))
place(u[2], at: (-20mm, 12mm))
place(m[2], at: (20mm, 12mm))
place(uc, at: (-20mm, -5mm))
place(mc, at: (20mm, -5mm))
place(r, at: (0mm, -5mm))
let g1 = track([tg.p], width: 0.3mm, path: [via(id: "g", at: (-10mm, 13mm))])
let z1 = zone(gnd, on: inner(1), area: rect(58mm, 38mm))
let z2 = zone(gnd, on: inner(2), area: rect(58mm, 38mm))
let ts = track([us.p, ms.p], width: 0.2mm, path: [manual])
let t0 = track([u[0].p, m[0].p], width: 0.2mm, path: [
  node(id: "a", at: (0mm, 3mm)), node(id: "b", at: (0.6mm, 3.8mm)), node(id: "c", at: (1.2mm, 3mm)),
])
let t1 = track([u[1].p, m[1].p], width: 0.2mm, path: [
  node(id: "a", at: (0mm, 6mm)), node(id: "b", at: (1.2mm, 7.6mm)), node(id: "c", at: (2.4mm, 6mm)),
])
let t2 = track([u[2].p, m[2].p], width: 0.2mm, path: [ //~ warning si.return_via
  via(id: "a", at: (-10mm, 12mm)), via(id: "b", at: (10mm, 12mm), span: (bottom, top)),
])
let k1 = track([uc.p, r.a], width: 0.2mm, path: [manual])
let k2 = track([r.b, mc.p], width: 0.2mm, path: [manual])
match_length([dq0, dq1], within: 1mm, to: dqs) //~ error si.skew
match_length([dq0, dqs], within: 1mm)
max_vias(t2, 1) //~ error si.vias
max_vias(t0, 0)
path_length(t0.a, t0.c, max: 1.9mm) //~ error si.length
let longer = path_length(t0.a, t0.c, max: 2.1mm)
max_delay(dqs, 200ps) //~ error si.delay
max_delay(dq0, 280ps)
let clock = xsignal("clock", from: uc.p, to: mc.p)
max_length(clock, 39mm) //~ error si.length
max_length(xsignal("again", from: uc.p, to: mc.p), 39.2mm)
max_parallel(dqs, victim: dq0, length: 30mm, gap: 3mm) //~ warning si.parallel
max_parallel(dqs, victim: dq1, length: 30mm, gap: 3mm)

// --- case: delays
// Two signals of 40 mm, `b` between planes: slower by the permittivity of the laminate against that of a line half in air.
use std::units::*
use std::electrical::*
use std::fab::JlcpcbStandard4L
use std::passive::TestPoint

board Main() {
  net gnd is Return
  net a { rise_time: 0.3ns }
  net b { rise_time: 0.3ns }
  let tg = TestPoint() { p: gnd }
  let ua = TestPoint() { p: a }
  let ma = TestPoint() { p: a }
  let ub = TestPoint() { p: b }
  let mb = TestPoint() { p: b }
}
context Default {
  root: Main()
  target: JlcpcbStandard4L
}
// --- file: case.pcb.zap
use std::layers::*
use std::si::*

board_outline(rect(60mm, 40mm))
stackup_region(Jlc04161H_7628, area: rect(60mm, 40mm))
place(tg, at: (-27mm, 0mm))
place(ua, at: (-20mm, 8mm))
place(ma, at: (20mm, 8mm))
place(ub, at: (-20mm, -8mm))
place(mb, at: (20mm, -8mm))
let g1 = track([tg.p], width: 0.3mm, path: [via(id: "g", at: (-25mm, 0mm))])
let z1 = zone(gnd, on: inner(1), area: rect(58mm, 20mm, at: (0mm, 9mm)))
let z2 = zone(gnd, on: inner(2), area: rect(58mm, 38mm))
let z3 = zone(gnd, on: top, area: rect(58mm, 21mm, at: (0mm, -8.5mm)))
let ta = track([ua.p, ma.p], width: 0.2mm, path: [manual])
let tb = track([ub.p, mb.p], width: 0.2mm, path: [
  via(id: "x", at: (-19mm, -8mm), span: (top, inner(1))), via(id: "y", at: (19mm, -8mm), span: (inner(1), top)),
])
match_length([a, b], within: 1mm)
match_delay([a, b], within: 20ps) //~ error si.skew

// --- case: planes
// A slot in the plane under a pair, a line too narrow for its profile, and what a design asks of its supplies.
use std::units::*
use std::electrical::*
use std::iface::DiffPair
use std::fab::JlcpcbStandard4L
use std::passive::TestPoint

board Main() {
  net gnd is Return
  net dp { rise_time: 2ns }
  net dn { rise_time: 2ns }
  let usb = DiffPair() { p: dp, n: dn }
  let tg = TestPoint() { p: gnd }
  let jp = TestPoint() { p: usb.p }
  let jn = TestPoint() { p: usb.n }
  let mp = TestPoint() { p: usb.p }
  let mn = TestPoint() { p: usb.n }
}
context Default {
  root: Main()
  target: JlcpcbStandard4L
}
// --- file: case.pcb.zap
use std::layers::*
use std::si::*

board_outline(rect(60mm, 20mm))
stackup_region(Jlc04161H_7628, area: rect(60mm, 20mm))
place(tg, at: (-22.5mm, 5mm))
place(jp, at: (-22.5mm, 0.84mm))
place(mp, at: (22.5mm, 0.84mm))
place(jn, at: (-22.5mm, -0.84mm))
place(mn, at: (22.5mm, -0.84mm))
let g1 = track([tg.p], width: 0.3mm, path: [via(id: "g", at: (-20mm, 5mm))])
let z1 = zone(gnd, on: inner(1), area: rect(58mm, 18mm) - rect(2mm, 14mm, at: (0mm, 0mm)))
let line = impedance_profile(diff: 90Ω ± 10%, on: [top], reference: gnd, gap: 0.2mm)
let tp = track([jp.p, mp.p], width: 0.15mm, path: [ //~ warning si.return_gap
  node(id: "l", at: (-21.7mm, 0.24mm)), node(id: "r", at: (21.7mm, 0.24mm)),
])
let tn = track([jn.p, mn.p], width: 0.15mm, path: [
  node(id: "l", at: (-21.7mm, -0.24mm)), node(id: "r", at: (21.7mm, -0.24mm)),
])
profile([tp], to: line) //~ warning si.impedance
return_path(dp)
supply_vias(tg.p, count: 2, within: 5mm) //~ warning pdn.vias
let fewer = supply_vias(tg.p, count: 1, within: 4mm)
plane_cover(tg, of: gnd, on: inner(1), min: 90%)
plane_cover(tg, of: gnd, on: bottom, min: 50%) //~ warning pdn.cover
plane_neck(of: gnd, on: inner(1), min: 3mm) //~ warning pdn.neck
let narrower = plane_neck(of: gnd, on: inner(1), min: 1mm)

// --- case: ways
// An xSignal goes through what passes a signal on; a part of which nothing is said does not.
use std::units::*
use std::electrical::Net
use std::si::*
use std::passive::TestPoint

component Array() {
  port a: Net
  port b: Net
}
module Main() {
  net x
  net y
  net z
  let t = TestPoint() { p: x }
  let u = TestPoint() { p: y }
  let v = TestPoint() { p: z }
  let known = Array() { a: x, b: y }
  let unknown = Array() { a: y, b: z }
  passes(known.a, known.b)
  xsignal("short", from: t.p, to: u.p)
  xsignal("long", from: t.p, to: v.p) //~ error si.no_path
}
