// --- case: placement
// The relations between parts, pins, submodules and regions. Hard bounds hold for the stated poses.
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
  let t: [TestPoint; 4] = TestPoint() { p: a }
  let p = Pair() { a: a, b: b }
}
// --- file: case.pcb.zap
place(t[0], at: (0mm, 0mm))
place(t[1], at: (3mm, 4mm))
// The others are the placer's to put.
dist(t[0], t[1], eq: 5mm)
dist_x(t[0], t[1], min: 2mm, max: 3mm)
dist_y(t[0], t[1], eq: 4mm)
near(t[0], t[1], max: 6mm)
near(r, t[2])
near(p, r, prefer: lower)
apart(t[2], p, min: 5mm, prefer: higher)
clearance(t[1], r, min: 1mm)
inside(t[3], rect(30mm, 30mm), margin: 2mm)
outside(r, circle(d: 4mm))
same_side(r, p)
align([t[0], t[2]], axis: x)
align([r, t[3]], shape: column, pitch: 6mm)
symmetric(t[2], t[3], about: segment((7.5mm, 0mm), (7.5mm, 10mm)))
distribute([t[0], t[2], t[3]], axis: x)
order([t[0], t[2], t[3]], axis: x)
compact(p, max: 100mm2)
loop(r.a, p.r1.a, p.r1.b, r.b, max: 50mm2, prefer: lower)

// --- case: pads_of_a_pin
// A pin with several pads: `pads_of` names them one by one, so each capacitor gets its own. The distance counts from the
// edge of the pad. `pad_of` is a point, too.
use std::units::*
use std::electrical::Net
use std::package::{Package, PadId}
use std::passive::Capacitor

component Mcu(package: Package = Soic(8), pads: {Pin: PadId} = {vcc: [1, 5], gnd: [2, 3, 4, 6, 7, 8]}) {
  port vcc: Net
  port gnd: Net
}
board Main() {
  port vcc: Net
  port gnd: Net
  let u = Mcu() { vcc: vcc, gnd: gnd }
  let c: [Capacitor; 2] = Capacitor(value: 100nF, package: ChipCap(I0402)) { a: vcc, b: gnd }
}
// --- file: case.pcb.zap
place(u, at: (0mm, 0mm))
near(c, pads_of(u.vcc, [1, 5]), max: 1mm)
dist_x(pad_of(u.vcc, 1), pad_of(u.vcc, 5), min: 4mm)
near(c[0], pad_of(u.vcc, 2)) //~ error type.mismatch
// --- case: tracks
// The relations of routing and length tuning, on copper that meets them; `between` and `within` limit one to a stretch.
use std::units::*
use std::electrical::Net
use std::layout::ImpedanceProfile
use std::passive::TestPoint

board Main() {
  port p: Net
  port n: Net
  port q: Net
  port s: Net
  port v: Net
  port w: Net
  port gnd: Net
  let tp: [TestPoint; 2] = TestPoint() { p: p }
  let tn: [TestPoint; 2] = TestPoint() { p: n }
  let tq: [TestPoint; 2] = TestPoint() { p: q }
  let ts: [TestPoint; 2] = TestPoint() { p: s }
  let tv: [TestPoint; 2] = TestPoint() { p: v }
  let tw: [TestPoint; 2] = TestPoint() { p: w }
  let g = TestPoint() { p: gnd }
}
// --- file: case.pcb.zap
place(tp[0], at: (0mm, 3mm))
place(tp[1], at: (30mm, 3mm))
place(tn[0], at: (0mm, -3mm))
place(tn[1], at: (30mm, -3mm))
place(tq[0], at: (0mm, -10mm))
place(tq[1], at: (30mm, -10mm))
place(ts[0], at: (0mm, -20mm))
place(ts[1], at: (20mm, -30mm))
place(tv[0], at: (36mm, -20mm))
place(tv[1], at: (36mm, -30mm))
place(tw[0], at: (44mm, -20mm))
place(tw[1], at: (54mm, -30mm))
place(g, at: (40mm, 0mm))
let dp = track([tp[0].p, tp[1].p], width: 0.2mm, path: [node(id: "a", at: (5mm, 0.2mm)), node(id: "b", at: (25mm, 0.2mm))])
let dn = track([tn[0].p, tn[1].p], width: 0.2mm, path: [node(id: "a", at: (5mm, -0.2mm)), node(id: "b", at: (25mm, -0.2mm))])
let line = track([tq[0].p, tq[1].p], width: 0.2mm)
let turn = track([ts[0].p, ts[1].p], width: 0.2mm, path: [node(id: "k", at: (20mm, -20mm))])
let fall = track([tv[0].p, tv[1].p], width: 0.2mm)
let slant = track([tw[0].p, tw[1].p], width: 0.2mm, path: [manual])
bundle([dp, dn], spacing: 0.2mm)
profile([line], to: ImpedanceProfile { single: 90Ω ± 50%, diff: None, layers: [top], reference: gnd })
same_length([dp, dn], tol: 0.5mm)
path_length(dp.a, dp.b, eq: 20mm ± 0.2mm)
skew(dp, dn, max: 0.1mm)
max_vias(dp, 0)
parallel(dp, dn, between: (dp.a, dp.b))
follow(dn, dp, offset: 0.4mm, between: (dp.a, dp.b))
no_cross(dp, dn)
straight(dp, within: rect(5mm, 5mm, at: (15mm, 0mm)))
straight(line)
bend_radius(turn, min: 2mm)
horizontal(line)
vertical(fall)
dir(slant, eq: 135deg)
perpendicular(line, segment((0mm, 0mm), (0mm, 1mm)))
angle(line, segment((0mm, 0mm), (1mm, 1mm)), eq: 45deg)
collinear(line, segment((40mm, -10mm), (50mm, -10mm)))
tangent(line, boundary(circle(d: 4mm, center: (10mm, -12mm))))
equal(line, segment((0mm, 0mm), (0mm, 30mm)))
ratio(line, segment((0mm, 0mm), (0mm, 15mm)), eq: 2)
on(dp.a, segment((5mm, -5mm), (5mm, 5mm)))
midpoint((15mm, -10mm), line)
coincident(dp.b, (25mm, 0.2mm))
dist(dp.a, dp.b, eq: 20mm)
dist_x(dp.a, dp.b, min: 19mm)
dist_y(dp.a, dn.a, eq: -0.4mm)
near(line, tn[0], max: 8mm)
apart(line, dp, min: 5mm)
clearance(turn, tn[1], min: 5mm)
inside(line, rect(40mm, 4mm, at: (15mm, -10mm)), margin: 0.5mm)
outside(turn, circle(d: 4mm))
fixed(dp.a)

// --- case: tracks_unmet
// The same relations where the copper does not meet them, which is led by hand: the router would keep some.
use std::units::*
use std::electrical::Net
use std::passive::TestPoint

board Main() {
  port p: Net
  port n: Net
  port q: Net
  let tp: [TestPoint; 2] = TestPoint() { p: p }
  let tn: [TestPoint; 2] = TestPoint() { p: n }
  let tq: [TestPoint; 2] = TestPoint() { p: q }
}
// --- file: case.pcb.zap
place(tp[0], at: (0mm, 3mm))
place(tp[1], at: (30mm, 3mm))
place(tn[0], at: (0mm, -3mm))
place(tn[1], at: (30mm, -6mm))
place(tq[0], at: (10mm, 10mm))
place(tq[1], at: (12mm, -10mm))
let dp = track([tp[0].p, tp[1].p], width: 0.2mm, path: [node(id: "a", at: (5mm, 0.2mm)), node(id: "b", at: (25mm, 0.2mm))])
let dn = track([tn[0].p, tn[1].p], width: 0.2mm, path: [manual])
let cut = track([tq[0].p, tq[1].p], width: 0.2mm, path: [
  via(id: "down", at: (10mm, 8mm), span: (top, bottom)), via(id: "up", at: (12mm, -8mm), span: (bottom, top)),
])
parallel(dp, dn) //~ error layout.relation
follow(dn, dp, offset: 0.4mm) //~ error layout.relation
no_cross(dp, cut) //~ error layout.relation
straight(dp) //~ error layout.relation
bend_radius(dp, min: 200mm) //~ error layout.relation
horizontal(dn) //~ error layout.relation
vertical(dn) //~ error layout.relation
dir(dn, eq: 10deg) //~ error layout.relation
perpendicular(dn, segment((0mm, 0mm), (0mm, 1mm))) //~ error layout.relation
angle(dn, segment((0mm, 0mm), (1mm, 1mm)), eq: 45deg) //~ error layout.relation
collinear(dn, segment((40mm, -10mm), (50mm, -10mm))) //~ error layout.relation
tangent(dn, boundary(circle(d: 4mm, center: (10mm, -12mm)))) //~ error layout.relation
equal(dn, segment((0mm, 0mm), (0mm, 40mm))) //~ error layout.relation
ratio(dn, segment((0mm, 0mm), (0mm, 15mm)), eq: 3) //~ error layout.relation
on(dp.a, segment((6mm, -5mm), (6mm, 5mm))) //~ error layout.relation
midpoint((14mm, -10mm), dn) //~ error layout.relation
coincident(dp.b, (26mm, 0.2mm)) //~ error layout.relation
dist(dp.a, dp.b, eq: 21mm) //~ error layout.relation
dist_x(dp.a, dp.b, max: 19mm) //~ error layout.relation
dist_y(dp.a, dp.b, eq: 1mm) //~ error layout.relation
near(dn, tp[0], max: 1mm) //~ error layout.relation
apart(dn, dp, min: 15mm) //~ error layout.relation
clearance(dn, tp[1], min: 25mm) //~ error layout.relation
inside(dn, rect(10mm, 4mm)) //~ error layout.relation
outside(dn, rect(10mm, 10mm, at: (15mm, -5mm))) //~ error layout.relation

// --- case: tracks_searched
// The shortest way between the pads breaks each of these relations, and the router takes another one.
use std::units::*
use std::electrical::Net
use std::passive::TestPoint

board Main() {
  net a
  net b
  net c
  net d
  net e
  net f
  net g
  net p
  net n
  net k
  let ta: [TestPoint; 2] = TestPoint() { p: a }
  let tb: [TestPoint; 2] = TestPoint() { p: b }
  let tc: [TestPoint; 2] = TestPoint() { p: c }
  let td: [TestPoint; 2] = TestPoint() { p: d }
  let te: [TestPoint; 2] = TestPoint() { p: e }
  let tf: [TestPoint; 2] = TestPoint() { p: f }
  let tg: [TestPoint; 2] = TestPoint() { p: g }
  let tp: [TestPoint; 2] = TestPoint() { p: p }
  let tn: [TestPoint; 2] = TestPoint() { p: n }
  let tk: [TestPoint; 2] = TestPoint() { p: k }
}
// --- file: case.pcb.zap
board_outline(rect(70mm, 70mm))
place(ta[0], at: (-25mm, 25mm))
place(ta[1], at: (-8mm, 25mm))
place(tb[0], at: (-15mm, 30mm), side: bottom)
place(tb[1], at: (-15mm, 20mm), side: bottom)
place(tc[0], at: (-30mm, 5mm))
place(tc[1], at: (-4mm, 5mm))
place(td[0], at: (-19mm, 5mm))
place(td[1], at: (-15mm, 5mm))
place(te[0], at: (6mm, 25mm))
place(te[1], at: (30mm, 25mm))
place(tk[0], at: (18mm, 26mm))
place(tf[0], at: (8mm, 10mm))
place(tf[1], at: (28mm, -8mm))
place(tg[0], at: (6mm, -20mm))
place(tg[1], at: (30mm, -20mm))
place(tp[0], at: (-30mm, -20mm))
place(tp[1], at: (-4mm, -20mm))
place(tn[0], at: (-30mm, -22mm))
place(tn[1], at: (-4mm, -22mm))
place(tk[1], at: (-17mm, -19.6mm))
let one = track([ta[0].p, ta[1].p], width: 0.2mm)
let two = track([tb[0].p, tb[1].p], on: bottom, width: 0.2mm)
let three = track([tc[0].p, tc[1].p], width: 0.2mm)
let four = track([td[0].p, td[1].p], width: 0.2mm)
let five = track([te[0].p, te[1].p], width: 0.2mm)
let six = track([tf[0].p, tf[1].p], width: 0.2mm)
let seven = track([tg[0].p, tg[1].p], width: 0.2mm)
let first = track([tp[0].p, tp[1].p], width: 0.2mm)
let second = track([tn[0].p, tn[1].p], width: 0.2mm)
no_cross(one, two)
apart(three, four, min: 3mm)
clearance(five, tk[0], min: 3mm)
inside(six, rect(4mm, 24mm, at: (8mm, 0mm)) + rect(26mm, 4mm, at: (18mm, -8mm)))
outside(seven, circle(d: 8mm, center: (18mm, -20mm)))
follow(second, first, offset: 2mm)

// --- case: tracks_in_turn
// Tracks that can only keep a relation if the first of them makes way, a bundle that makes way, and one stretch that is
// followed.
use std::units::*
use std::electrical::Net
use std::passive::TestPoint

board Main() {
  net a
  net b
  net c
  net d
  net e
  net f
  net g
  net h
  net i
  let ta: [TestPoint; 2] = TestPoint() { p: a }
  let tb: [TestPoint; 2] = TestPoint() { p: b }
  let tc: [TestPoint; 2] = TestPoint() { p: c }
  let td: [TestPoint; 2] = TestPoint() { p: d }
  let te: [TestPoint; 2] = TestPoint() { p: e }
  let tf: [TestPoint; 2] = TestPoint() { p: f }
  let tg: [TestPoint; 2] = TestPoint() { p: g }
  let th: [TestPoint; 2] = TestPoint() { p: h }
  let ti: [TestPoint; 2] = TestPoint() { p: i }
}
// --- file: case.pcb.zap
board_outline(rect(60mm, 90mm))
place(ta[0], at: (-15mm, 30mm))
place(ta[1], at: (15mm, 30mm))
place(tb[0], at: (0mm, 35mm), side: bottom)
place(tb[1], at: (0mm, 25mm), side: bottom)
let one = track([ta[0].p, ta[1].p], width: 0.2mm)
let two = track([tb[0].p, tb[1].p], on: bottom, width: 0.2mm)
no_cross(one, two)
inside(two, rect(4mm, 14mm, at: (0mm, 30mm)))
place(tc[0], at: (-20mm, 12mm))
place(tc[1], at: (20mm, 12mm))
place(td[0], at: (-5mm, 13mm))
place(td[1], at: (5mm, 13mm))
let three = track([tc[0].p, tc[1].p], width: 0.2mm)
let four = track([td[0].p, td[1].p], width: 0.2mm)
apart(three, four, min: 3mm)
place(te[0], at: (-20mm, -2mm))
place(te[1], at: (20mm, -2mm))
place(tf[0], at: (-20mm, 0mm))
place(tf[1], at: (20mm, 0mm))
place(tg[0], at: (-6mm, 1mm))
place(tg[1], at: (6mm, 1mm))
let five = track([te[0].p, te[1].p], width: 0.2mm)
let six = track([tf[0].p, tf[1].p], width: 0.2mm)
let seven = track([tg[0].p, tg[1].p], width: 0.2mm)
bundle([five, six], spacing: 0.2mm)
apart(six, seven, min: 2mm)
place(th[0], at: (-20mm, -18mm))
place(th[1], at: (20mm, -18mm))
place(ti[0], at: (-22mm, -12mm))
place(ti[1], at: (22mm, -12mm))
let eight = track([th[0].p, th[1].p], width: 0.2mm, path: [
  node(id: "a", at: (-10mm, -18mm)), node(id: "b", at: (10mm, -18mm)),
])
let nine = track([ti[0].p, ti[1].p], width: 0.2mm)
follow(nine, eight, offset: 1mm, between: (eight.a, eight.b))
// --- case: tracks_exclude
// Each of the two can be kept, but not both.
use std::units::*
use std::electrical::Net
use std::passive::TestPoint

board Main() {
  net a
  let ta: [TestPoint; 2] = TestPoint() { p: a }
}
// --- file: case.pcb.zap
board_outline(rect(40mm, 40mm))
place(ta[0], at: (-12mm, 0mm))
place(ta[1], at: (12mm, 0mm))
let t = track([ta[0].p, ta[1].p], width: 0.2mm) //~ warning route.unrouted "both `inside(t, an area)` and `outside(t, an area)`"
inside(t, rect(30mm, 6mm))
outside(t, rect(4mm, 12mm))

// --- case: tracks_wrong
// A relation of tracks whose subject is none of this module, or that has no meaning for one.
use std::units::*
use std::electrical::Net
use std::passive::TestPoint

board Main() {
  port p: Net
  let tp: [TestPoint; 2] = TestPoint() { p: p }
}
// --- file: case.pcb.zap
let dp = track([tp[0].p, tp[1].p], width: 0.2mm, path: [auto(), node(id: "a"), auto()])
same_side(dp, tp[0]) //~ error type.mismatch
near(dp, tp[0], prefer: lower) //~ error type.mismatch
follow(dp, dp, offset: 0mm) //~ error type.mismatch
fixed(dp.a) //~ error type.mismatch
straight(dp, between: (dp.a, dp.a)) //~ error type.mismatch
path_length(tp[0], dp.a, max: 3mm) //~ error type.mismatch

// --- case: sheet
// The relations between symbols.
use std::units::*
use std::electrical::Net
use std::passive::{Resistor, TestPoint}

board Main() {
  port a: Net
  port b: Net
  let r: [Resistor; 4] = Resistor(value: 1kΩ) { a: a, b: b }
  let s = Resistor(value: 1kΩ) { a: a, b: b }
  let t: [TestPoint; 4] = TestPoint() { p: a }
}
// --- file: case.sch.zap
align(r, shape: grid, pitch: 25.4mm)
near(s, r[0], max: 5.08mm)
apart(t[0], s, min: 12.7mm)
clearance(t[1], t[0], min: 2.54mm)
dist(t[2], t[0], min: 25.4mm)
symmetric(t[2], t[3], about: segment((0mm, 0mm), (0mm, 10mm)))

// --- case: sheet_wrong
// What means nothing for symbols, or cannot hold on a sheet.
use std::units::*
use std::electrical::Net
use std::passive::Resistor

board Main() {
  port a: Net
  port b: Net
  let r: [Resistor; 3] = Resistor(value: 1kΩ) { a: a, b: b }
}
// --- file: case.sch.zap
same_side(r[0], r[1]) //~ error sch.invalid
align(r, shape: circle, pitch: 10mm) //~ error sch.invalid
apart(r[0], r[1]) //~ error sch.invalid
symmetric(r[0], r[1], about: segment((0mm, 0mm), (10mm, 10mm))) //~ error sch.invalid
inside(r[0], rect(10mm, 10mm)) //~ error sch.invalid

// --- case: violated
// A violated hard part is a finding at the relation; the soft part is only a score.
use std::units::*
use std::electrical::Net
use std::passive::TestPoint

board Main() {
  port a: Net
  let t: [TestPoint; 3] = TestPoint() { p: a }
}
// --- file: case.pcb.zap
place(t, at: axis(n: 3, pitch: 10mm))
near(t[0], t[1], max: 3mm) //~ error layout.relation
apart(t[1], t[2], prefer: higher)
near(t[0], t[2], prefer: lower)

// --- case: contradiction
use std::units::*
use std::electrical::Net
use std::passive::TestPoint

board Main() {
  port a: Net
  let t: [TestPoint; 2] = TestPoint() { p: a }
}
// --- file: case.pcb.zap
dist(t[0], t[1], max: 3mm)
let far = dist(t[0], t[1], min: 5mm) //~ error fact.conflict

// --- case: subjects
// Subjects are checked by kind; an unbound relation is unique per pair of subjects.
use std::units::*
use std::electrical::Net
use std::passive::TestPoint

board Main() {
  port a: Net
  let t: [TestPoint; 3] = TestPoint() { p: a }
}
// --- file: case.pcb.zap
near(t[0], 3mm) //~ error type.mismatch
parallel(segment((0mm, 0mm), (1mm, 0mm)), t[1]) //~ error type.mismatch
near(t[0], t[1])
near(t[0], t[2])
near(t[0], t[1], max: 3mm) //~ error fact.duplicate
loop(t[0].p, t[1].p) //~ error type.mismatch
loop(t[2]) //~ error type.mismatch
loop(t[0], t[1], t[0]) //~ error type.mismatch
horizontal(t[0]) //~ error type.mismatch

// --- case: replaced
// A relation is a fact, so an outer scope patches it at its identity.
use std::units::*
use std::electrical::Net
use ./cell::Cell

board Main() {
  port a: Net
  let c = Cell() { a: a }
  override c#near@t(b: u) { max: 9mm }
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
place(t, at: (0mm, 0mm))
place(u, at: (8mm, 0mm))
near(t, u, max: 2mm)

// --- case: solved
// The placer puts what has no pose where every relation holds: the relations of `solved` and `arranged` are those of `unmet`, which states poses.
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
  let hub = TestPoint() { p: a }
  let t: [TestPoint; 10] = TestPoint() { p: a }
  let p = Pair() { a: a, b: b }
  let r = Resistor(value: 1kΩ) { a: a, b: b }
  let c = Resistor(value: 1kΩ) { a: a, b: b }
}
// --- file: case.pcb.zap
place(hub, at: (0mm, 0mm))
place(r, at: (-40mm, 0mm))
fixed(hub)
near(t[0], hub, max: 2mm)
apart(t[1], hub, min: 15mm)
clearance(t[2], hub, min: 12mm)
dist(t[3], hub, eq: 9mm)
dist_x(hub, t[4], eq: 20mm)
dist_y(hub, t[4], min: 5mm, max: 6mm)
coincident(t[5], (40mm, 0mm))
concentric(t[6], rel(hub, (40mm, 10mm)))
on(t[7], segment((50mm, -10mm), (50mm, 10mm)))
midpoint(t[8], segment((60mm, 0mm), (60mm, 10mm)))
inside(t[9], rect(8mm, 8mm, at: (0mm, -40mm)), margin: 1mm)
outside(t[1], circle(d: 25mm))
same_side(t[0], hub)
compact(p, max: 100mm2)
loop(r.a, c.a, c.b, r.b, max: 80mm2)

// --- case: arranged
// The same for relations about several parts in an order.
use std::units::*
use std::electrical::Net
use std::passive::TestPoint

board Main() {
  port a: Net
  let row: [TestPoint; 3] = TestPoint() { p: a }
  let col: [TestPoint; 3] = TestPoint() { p: a }
  let ring: [TestPoint; 5] = TestPoint() { p: a }
  let grid: [TestPoint; 4] = TestPoint() { p: a }
  let even: [TestPoint; 3] = TestPoint() { p: a }
  let m: [TestPoint; 2] = TestPoint() { p: a }
}
// --- file: case.pcb.zap
place(row[0], at: (0mm, 60mm))
place(col[0], at: (60mm, 60mm))
place(ring[0], at: (30mm, 40mm))
place(grid[0], at: (0mm, 40mm))
place(even[0], at: (0mm, 20mm))
align([row[0], row[1], row[2]], shape: row, pitch: 5mm)
align([col[0], col[1], col[2]], shape: column, pitch: 5mm)
align(ring, shape: circle, pitch: 6mm)
align(grid, shape: grid, pitch: 5mm)
align(even, axis: x)
distribute(even, axis: x)
order(even, axis: x)
dist_x(even[0], even[2], eq: 20mm)
symmetric(m[0], m[1], about: segment((-20mm, 0mm), (-20mm, 10mm)))
dist_x(m[0], m[1], min: 6mm)

// --- case: unmet
// The same relations where the stated poses do not meet them.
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
  let hub = TestPoint() { p: a }
  let t = TestPoint() { p: a }
  let u: [TestPoint; 5] = TestPoint() { p: a }
  let p = Pair() { a: a, b: b }
  let r = Resistor(value: 1kΩ) { a: a, b: b }
  let c = Resistor(value: 1kΩ) { a: a, b: b }
}
// --- file: case.pcb.zap
place(hub, at: (0mm, 0mm))
place(t, at: (10mm, 1mm), side: bottom)
place(u[0], at: (0mm, 30mm))
place(u[1], at: (10mm, 31mm))
place(u[2], at: (30mm, 30mm))
place(u[3], at: (20mm, 30mm))
place(u[4], at: (0mm, 40mm))
place(p.r1, at: (0mm, 60mm))
place(p.r2, at: (30mm, 90mm))
place(r, at: (-40mm, 0mm))
place(c, at: (-40mm, 40mm))
near(t, hub, max: 2mm) //~ error layout.relation
apart(u[0], hub, min: 40mm) //~ error layout.relation
clearance(t, hub, min: 12mm) //~ error layout.relation
dist(t, hub, eq: 9mm) //~ error layout.relation
dist_x(hub, t, eq: 20mm) //~ error layout.relation
dist_y(hub, t, min: 5mm, max: 6mm) //~ error layout.relation
coincident(t, (40mm, 0mm)) //~ error layout.relation
concentric(t, rel(hub, (40mm, 10mm))) //~ error layout.relation
on(t, segment((50mm, -10mm), (50mm, 10mm))) //~ error layout.relation
midpoint(t, segment((10mm, 0mm), (10mm, 10mm))) //~ error layout.relation
inside(t, rect(8mm, 8mm), margin: 1mm) //~ error layout.relation
outside(t, circle(d: 25mm)) //~ error layout.relation
same_side(t, hub) //~ error layout.relation
align([u[0], u[1], u[2]], shape: row, pitch: 10mm) //~ error layout.relation
align([u[0], u[4], u[1]], shape: column, pitch: 5mm) //~ error layout.relation
align(u, shape: circle, pitch: 6mm) //~ error layout.relation
let square = align(u, shape: grid) //~ error layout.relation
align([hub, t], axis: x) //~ error layout.relation
distribute([u[0], u[1], u[2]], axis: x) //~ error layout.relation
order(u, axis: x) //~ error layout.relation
symmetric(hub, t, about: segment((-20mm, 0mm), (-20mm, 10mm))) //~ error layout.relation
compact(p, max: 100mm2) //~ error layout.relation
loop(r.a, c.a, c.b, r.b, max: 20mm2) //~ error layout.relation
parallel(segment((0mm, 0mm), (1mm, 0mm)), segment((0mm, 0mm), (1mm, 1mm))) //~ error layout.relation

// --- case: solved_too
// What a design states between a part with a pose and one that the placer cannot bring there is a finding as well.
use std::units::*
use std::electrical::Net
use std::passive::TestPoint

board Main() {
  port a: Net
  let t: [TestPoint; 2] = TestPoint() { p: a }
  let u = TestPoint() { p: a }
}
// --- file: case.pcb.zap
place(t[0], at: (0mm, 0mm))
place(t[1], at: (40mm, 0mm))
near(u, t[0], max: 2mm) //~ error layout.relation
near(u, t[1], max: 2mm)

// --- case: purposes
// What a purpose asks for is checked at the purpose; a loop comes back through the part of the pin.
use std::units::*
use std::electrical::{Net, Decoupling, Return}
use std::design::purpose
use std::passive::{Capacitor, Resistor}

board Main() {
  port v: Net
  port gnd: Net is Return
  let u = Resistor(value: 1kΩ) { a: v, b: gnd }
  let near_by = Capacitor(value: 100nF) { a: v, b: gnd }
  let far_off = Capacitor(value: 100nF) { a: v, b: gnd }
  let solved = Capacitor(value: 100nF) { a: v, b: gnd }
  purpose(near_by, Decoupling(u.a))
  purpose(far_off, Decoupling(u.a)) //~ error layout.relation
  purpose(solved, Decoupling(u.a))
}
// --- file: case.pcb.zap
place(u, at: (0mm, 0mm))
place(near_by, at: (0mm, 3mm))
place(far_off, at: (30mm, 0mm))

// --- case: groups
// Between modules the nearest pads count, between meanings those of every pair of their nets.
use std::units::*
use std::electrical::{Net, Analog, Clock}
use std::passive::TestPoint
use ./pair::Pair
board Main() {
  net sense is Analog
  net tick is Clock
  net tock is Clock
  net gnd
  let p = Pair() { a: sense, b: gnd }
  let q = Pair() { a: tick, b: gnd }
  let t = TestPoint() { p: tock }
}
// --- file: pair.zap
use std::units::*
use std::electrical::Net
use std::passive::Resistor

module Pair() {
  port a: Net
  port b: Net
  let r1 = Resistor(value: 1kΩ) { a: a, b: b }
  let r2 = Resistor(value: 1kΩ) { a: a, b: b }
}
// --- file: pair.pcb.zap
place(r1, at: (0mm, 0mm))
place(r2, at: (0mm, 5mm))
// --- file: case.pcb.zap
place(p, at: (0mm, 0mm))
place(q, at: (20mm, 0mm))
place(t, at: (0mm, 10mm))
near(p, q, max: 30mm)
apart(p, q, min: 30mm) //~ error layout.relation
apart(Analog, Clock, min: 10mm) //~ error layout.relation
apart(Clock, Clock, min: 5mm)
