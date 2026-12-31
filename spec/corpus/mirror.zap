// --- case: ok
// A mirrored copy of a module's layout on the same side of the board. Packages are not mirrored; pads that lie on
// their package's own x axis land exactly at the mirror image, so the copied copper meets them.
use std::units::*
use std::electrical::Net
use ./stage::Stage

board Main() {
  net i
  net o
  let left = Stage() { i: i, o: o }
  let right = Stage() { i: i, o: o }
  let below = Stage() { i: i, o: o }
}
// --- file: case.pcb.zap
board_outline(rect(40mm, 40mm))
place(left, at: (-6mm, 0mm))
place(right, at: (6mm, 0mm), mirror: y)
place(below, at: (-6mm, -8mm), mirror: x)

let centre = segment((0mm, -10mm), (0mm, 10mm))
symmetric(left.p.a, right.p.a, about: centre)
symmetric(left.q.a, right.q.a, about: centre)
symmetric(left.q.b, right.q.b, about: centre)
symmetric(left.link.n1, right.link.n1, about: centre)
dist_x(right.p.origin, right.q.origin, eq: -4mm)
dist_x(below.p.a, below.p.b, eq: 2mm)
dist_y(below.p.origin, below.q.origin, eq: -2mm)
// --- file: stage.zap
use std::units::*
use std::electrical::Net
use std::package::*

package Land() -> [layout, body] {
  pad("1", shape: rect(1mm, 1mm), at: (-1mm, 0mm))
  pad("2", shape: rect(1mm, 1mm), at: (1mm, 0mm))
}
component Link(package: Package = Custom(Land())) {
  port a: Net
  port b: Net
}
module Stage() {
  port i: Net
  port o: Net
  net mid
  let p = Link() { a: i, b: mid }
  let q = Link() { a: mid, b: o }
}
// --- file: stage.pcb.zap
place(p, at: (0mm, 0mm))
place(q, at: (4mm, 2mm), rot: 90deg)
let link = track([p.b, q.a], width: 0.3mm, path: [node(id: "n1", at: (4mm, 0mm))])
copper(mid, on: top, shape: rect(1mm, 1mm, at: (1mm, 0mm)))
keepout(rect(1mm, 1mm, at: (0mm, 3mm)), on: [top], of: parts)
// A signed distance holds in the module's own frame, so it holds in every copy.
dist_x(p.origin, q.origin, eq: 4mm)

// --- case: nested
// A module inside a mirrored one is mirrored with it, and two mirrors cancel. `side: bottom` is something else: it
// turns the whole module over, after `mirror`.
use std::units::*
use std::electrical::Net
use ./pair::Pair
use ./half::Half

board Main() {
  net n
  let one = Pair() { n: n }
  let two = Pair() { n: n }
  let under = Half() { n: n }
}
// --- file: case.pcb.zap
board_outline(rect(60mm, 60mm))
place(one, at: (0mm, 0mm))
place(two, at: (0mm, 20mm), mirror: y)
place(under, at: (0mm, -20mm), mirror: y, side: bottom)
dist_x(two.l.p.origin, two.l.q.origin, eq: -4mm)
dist_x(two.l.p.a, two.l.p.b, eq: -2mm)
dist_x(two.r.p.origin, two.r.q.origin, eq: 4mm)
dist_x(two.r.p.a, two.r.p.b, eq: 2mm)
dist_x(under.p.origin, under.q.origin, eq: 4mm)
dist_x(under.p.a, under.p.b, eq: 2mm)
// --- file: pair.zap
use std::electrical::Net
use ./half::Half

module Pair() {
  port n: Net
  let l = Half() { n: n }
  let r = Half() { n: n }
}
// --- file: pair.pcb.zap
place(l, at: (-6mm, 0mm))
place(r, at: (6mm, 0mm), mirror: y)
// --- file: half.zap
use std::units::*
use std::electrical::Net
use std::package::*

package Land() -> [layout, body] {
  pad("1", shape: rect(1mm, 1mm), at: (-1mm, 0mm))
  pad("2", shape: rect(1mm, 1mm), at: (1mm, 0mm))
}
component Link(package: Package = Custom(Land())) {
  port a: Net
  port b: Net
}
module Half() {
  port n: Net
  let p = Link() { a: n, b: n }
  let q = Link() { a: n, b: n }
}
// --- file: half.pcb.zap
place(p, at: (0mm, 0mm))
place(q, at: (4mm, 2mm))

// --- case: pads_elsewhere
// Pads 1 and 2 of `u` change places in the mirrored copy. The end of `w` follows its pin, the shape stays where the
// mirror puts it, and both are reported; pad 3 lies on the x axis and `v` still meets it. A bound that held in the
// module is checked again in the copy.
use std::units::*
use std::electrical::Net
use ./cell::Cell

board Main() {
  net a
  net b
  net c
  let left = Cell() { a: a, b: b, c: c }
  let right = Cell() { a: a, b: b, c: c }
}
// --- file: case.pcb.zap
board_outline(rect(60mm, 40mm))
place(left, at: (-10mm, 0mm))
place(right, at: (10mm, 0mm), mirror: y)
// --- file: cell.zap
use std::units::*
use std::electrical::Net
use std::package::*

package Three() -> [layout, body] {
  pad("1", shape: rect(0.8mm, 0.8mm), at: (-1mm, 1mm))
  pad("2", shape: rect(0.8mm, 0.8mm), at: (-1mm, -1mm))
  pad("3", shape: rect(0.8mm, 0.8mm), at: (1mm, 0mm))
}
package Land() -> [layout, body] {
  pad("1", shape: rect(1mm, 1mm), at: (-1mm, 0mm))
  pad("2", shape: rect(1mm, 1mm), at: (1mm, 0mm))
}
component Triple(package: Package = Custom(Three())) {
  port a: Net
  port b: Net
  port c: Net
}
component Link(package: Package = Custom(Land())) {
  port a: Net
  port b: Net
}
module Cell() {
  port a: Net
  port b: Net
  port c: Net
  let u = Triple() { a: a, b: b, c: c }
  let l = Link() { a: a, b: a }
  let m = Link() { a: c, b: c }
}
// --- file: cell.pcb.zap
place(u, at: (0mm, 0mm))
place(l, at: (-4mm, 1mm))
place(m, at: (4mm, 0mm))
let w = track([l.b, u.a], width: 0.3mm, path: [node(id: "n", at: (-2mm, 1mm))]) //~ warning layout.mirror_pad
let v = track([u.c, m.a], width: 0.3mm, path: [node(id: "n", at: (2mm, 0mm))])
let tab = copper(a, on: top, shape: rect(1mm, 1mm, at: (-1mm, 1.5mm))) //~ warning layout.mirror_pad
near(l.b, u.a, max: 1.2mm) //~ error layout.relation

// --- case: pads_of_submodules
// What counts is the mirror image of the module that states the copper: a part of a submodule that is mirrored itself
// lies unmirrored in the copy, and its pads change places all the same. Of a part on the other side, copper below it.
use std::units::*
use std::electrical::Net
use ./outer::Outer

board Main() {
  net a
  net b
  let left = Outer() { a: a, b: b }
  let right = Outer() { a: a, b: b }
}
// --- file: case.pcb.zap
board_outline(rect(80mm, 40mm))
place(left, at: (-20mm, 0mm))
place(right, at: (20mm, 0mm), mirror: y)
// --- file: upright.zap
use std::units::*
use std::electrical::Net
use std::package::*

package Two() -> [layout, body] {
  pad("1", shape: rect(0.8mm, 0.8mm), at: (0mm, 1mm))
  pad("2", shape: rect(0.8mm, 0.8mm), at: (0mm, -1mm))
}
component Upright(package: Package = Custom(Two())) {
  port a: Net
  port b: Net
}
// --- file: inner.zap
use std::electrical::Net
use ./upright::Upright

module Inner() {
  port a: Net
  port b: Net
  let u = Upright() { a: a, b: b }
}
// --- file: inner.pcb.zap
place(u, at: (0mm, 0mm))
// --- file: outer.zap
use std::electrical::Net
use ./inner::Inner
use ./upright::Upright

module Outer() {
  port a: Net
  port b: Net
  let i = Inner() { a: a, b: b }
  let t = Upright() { a: a, b: b }
}
// --- file: outer.pcb.zap
place(i, at: (0mm, 0mm), mirror: y)
place(t, at: (6mm, 0mm), side: bottom)
// In `i` pad 1 lies below already.
let upper = copper(b, on: top, shape: rect(1mm, 1mm, at: (0mm, 1mm))) //~ warning layout.mirror_pad
let lower = copper(b, on: top, shape: rect(1mm, 1mm, at: (0mm, -1mm)))
let far = copper(a, on: bottom, shape: rect(1mm, 1mm, at: (6mm, 1mm))) //~ warning layout.mirror_pad
let above = copper(a, on: top, shape: rect(1mm, 1mm, at: (6mm, 1mm)))

// --- case: repaired
// The deviating copy is an override at its path: an automatic span finds its way to the pad where it is.
use std::units::*
use std::electrical::Net
use ./cell::Cell

board Main() {
  net a
  net b
  let left = Cell() { a: a, b: b }
  let right = Cell() { a: a, b: b }
  override right#w { path: [auto()] }
}
// --- file: case.pcb.zap
board_outline(rect(60mm, 40mm))
place([left, right], at: [(-10mm, 0mm), (10mm, 0mm)], mirror: [None, y])
// --- file: cell.zap
use std::units::*
use std::electrical::Net
use std::package::*

package Two() -> [layout, body] {
  pad("1", shape: rect(0.8mm, 0.8mm), at: (0mm, 1mm))
  pad("2", shape: rect(0.8mm, 0.8mm), at: (0mm, -1mm))
}
component Upright(package: Package = Custom(Two())) {
  port a: Net
  port b: Net
}
module Cell() {
  port a: Net
  port b: Net
  let u = Upright() { a: a, b: b }
  let t = Upright() { a: a, b: b }
}
// --- file: cell.pcb.zap
place(u, at: (0mm, 0mm))
place(t, at: (4mm, 0mm))
let w = track([u.a, t.a], width: 0.3mm, path: [node(id: "n", at: (2mm, 1mm))])

// --- case: not_mirrored
// Only a module's layout has a mirror image: a part keeps its package, a board its copper.
use std::units::*
use std::electrical::Net
use std::passive::TestPoint

board Card() {
  net a
  let t = TestPoint() { p: a }
}
panel Main() {
  net a
  let card = Card()
  let t = TestPoint() { p: a }
}
// --- file: case.pcb.zap
place(card, at: (0mm, 0mm), mirror: y) //~ error layout.mirror
place(t, at: (30mm, 0mm), mirror: x) //~ error layout.mirror
