// --- case: ok
// The schematic file says how the module is drawn: poses, labels, wires, inline submodules, colours.
use std::units::*
use std::electrical::*
use std::passive::{Resistor, TestPoint}

module Pair() {
  port a: Net
  port b: Net
  let r1 = Resistor(value: 1kΩ) { a: a, b: b }
}
module Main() {
  port vin: Net is Supply
  port gnd: Net is Return
  net mid
  net en
  let r = Resistor(value: 1kΩ) { a: vin, b: mid }
  let s = Resistor(value: 1kΩ) { a: mid, b: gnd }
  let p = Pair() { a: mid, b: gnd }
  let t = TestPoint() { p: en }
}
// --- file: case.sch.zap
place(r, at: (20mm, 30mm), rot: 270deg)
place(s, at: (20mm, 5mm), mirror: true)
near(t, r.a)
align([r, s], axis: y)
label(vin, style: power)
label(gnd, style: ground)
label(mid)
label(en, style: input)
label(t.p, style: bidir)
wire(r.b, s.a, via: [(20mm, 20mm)])
expand(p)
style(nets where is Supply, color: "red", width: 0.5mm)

// --- case: errors
use std::units::*
use std::electrical::Net
use std::passive::Resistor

module Main() {
  port a: Net
  port b: Net
  let r = Resistor(value: 1kΩ) { a: a, b: b }
  let s = Resistor(value: 1kΩ) { a: a, b: b }
}
// --- file: case.sch.zap
place(r, at: (0mm, 0mm), rot: 45deg) //~ error sch.invalid
place(s, at: (0mm, 0mm), side: bottom) //~ error elab.unknown_arg
wire(r.a, s.b) //~ error sch.wire_net
wire(r.a, s.a, via: [(3mm, 4mm), (5mm, 9mm)]) //~ error sch.invalid
label(r, style: input) //~ error type.mismatch
expand(r) //~ error sch.invalid
style(a, color: "#12345") //~ error sch.invalid

// --- case: same_text
// Text never connects, so two nets that would read the same on one canvas are reported.
use std::electrical::Net
use std::passive::{Resistor, TestPoint}
use std::units::*
use ./inner::Inner

module Main() {
  port a: Net
  net mid
  let r = Resistor(value: 1kΩ) { a: a, b: mid }
  let t = TestPoint() { p: mid }
  let x = Inner() { a: a }
}
// --- file: case.sch.zap
expand(x) //~ warning sch.label_ambiguous
// --- file: inner.zap
use std::units::*
use std::electrical::Net
use std::passive::{Resistor, TestPoint}

module Inner() {
  port a: Net
  net mid
  let r = Resistor(value: 1kΩ) { a: a, b: mid }
  let t = TestPoint() { p: mid }
}
