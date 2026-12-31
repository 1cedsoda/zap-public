// --- case: ok
// Port block, `connect` and a net member over positional and keyed collections; a scalar joins every element.
use std::units::*
use std::electrical::Net
use std::passive::{Resistor, Led, LedColor, TestPoint}

enum Tap { Low, Mid, High }

module Main() {
  port data: [Net; 2]
  port vcc: Net
  net gnd { led.cathode }
  let r: [Resistor; 2] = Resistor(value: 1kΩ * (index + 1)) { a: data, b: led[index].anode }
  let led: [Led; 2] = Led(color: Red)
  let tap: {Tap: TestPoint} = TestPoint() { p: vcc }
  let named: {["in", "out"]: TestPoint} = TestPoint() { p: vcc }
  connect tap[Mid].p, named["in"].p
  assert r[1].value == 2kΩ
}

// --- case: slice
// `a[i..j]` is half open and keeps the positions of the slice, counted from 0.
use std::electrical::Net
use std::passive::TestPoint

module Main() {
  port bus: [Net; 4]
  let t: [TestPoint; 2] = TestPoint() { p: bus[1..3] }
  let u: [TestPoint; 2] = TestPoint() { p: [bus[0], bus[3]] }
}

// --- case: keys_differ
use std::electrical::Net
use std::passive::TestPoint

module Main() {
  port bus: [Net; 4]
  let t: [TestPoint; 3] = TestPoint() { p: bus } //~ error type.broadcast_keys
}

// --- case: keyed_and_positional
// A keyed and a positional collection never match by accident.
use std::electrical::Net
use std::passive::TestPoint

enum Tap { Low, High }
module Main() {
  port bus: [Net; 2]
  let t: {Tap: TestPoint} = TestPoint()
  connect t.p, bus //~ error type.broadcast_keys
}

// --- case: lattice
// Lattice keys are coordinates: clipping keeps the keys of the points that stay.
use std::units::*
use std::electrical::Net
use std::geometry::*
use std::passive::TestPoint

let pts = grid(pitch: (1mm, 1mm), n: (3, 2)).clip(rect(1.5mm, 5mm, at: (0mm, 0mm)))

module Main() {
  port gnd: Net
  let t: {keys(pts): TestPoint} = TestPoint() { p: gnd }
}

// --- case: keys
use std::electrical::Net
use std::passive::TestPoint

module Main() {
  port a: Net
  let t: {["x", "y", "x"]: TestPoint} = TestPoint() { p: a } //~ error collection.duplicate_key
  let u: [TestPoint; 2] = TestPoint() { p: a }
  connect u[2].p, a //~ error collection.index_out_of_range
  let v: {["x"]: TestPoint} = TestPoint() { p: a }
  connect v["z"].p, a //~ error collection.unknown_key
}

// --- case: fact_call
// One fact call over a collection is one fact per element.
use std::units::*
use std::electrical::*

module Main() {
  net a
  net b
  let fast = [a, b]
  require(fast, rise_time: <= 2ns)
}

// --- case: fact_arguments
// The arguments of a fact range over the keys together, also inside the call of a meaning.
use std::units::*
use std::electrical::*
use std::design::purpose
use std::relations::near
use std::passive::{Resistor, Capacitor}

enum Side { Left, Right }

component Amp() {
  port out: {Side: Net}
  port vdd: [Net; 2]
  port gnd: Net
}
board Main() {
  port cc: [Net; 2]
  net gnd is Return
  net v5 is Supply { voltage: 5V }
  let amp = Amp() { vdd: v5, gnd: gnd }
  let r_cc: [Resistor; 2] = Resistor(value: 5.1kΩ) { a: cc, b: gnd }
  purpose(r_cc, PullDown(r_cc.a))
  let c: [Capacitor; 2] = Capacitor(value: 1µF) { a: v5, b: gnd }
  purpose(c, Decoupling(of: amp.vdd))
  let r: {Side: Resistor} = Resistor(value: 1kΩ) { a: amp.out, b: gnd }
  purpose(r, PullDown(r.a))
  near(r, amp.out, max: 5mm)
  let one = Resistor(value: 1kΩ) { a: v5, b: v5 }
  purpose(one, Filter(amp.vdd))
}

// --- case: fact_keys_differ
use std::units::*
use std::electrical::*
use std::design::purpose
use std::passive::{Resistor, TestPoint}

module Main() {
  port cc: [Net; 3]
  port gnd: Net
  let t: [TestPoint; 3] = TestPoint() { p: cc }
  let r: [Resistor; 2] = Resistor(value: 5.1kΩ) { a: gnd, b: gnd }
  purpose(r, PullDown(cc)) //~ error type.broadcast_keys
}

// --- case: port_map
// A map in the port block of a keyed collection gives each element its entry.
use std::units::*
use std::electrical::*
use std::iface::Power
use std::passive::{Resistor, TestPoint}

enum Side { Left, Right }
module Load() {
  port pwr: Power
  let r = Resistor(value: 1kΩ) { a: pwr.vcc, b: pwr.gnd }
}
board Main() {
  port x: Net
  port y: Net
  port gnd: Net
  port main: Power
  port spare: Net
  let r: {Side: Resistor} = Resistor(value: 1kΩ) { a: gnd, b: {Left: x, Right: y} }
  let t: {["in", "out"]: TestPoint} = TestPoint() { p: {"in": x, "out": nc} }
  let load: {Side: Load} = Load() { pwr: {Left: main, Right: { vcc: spare, gnd: gnd }} }
  let both: {Side: Load} = Load() { pwr: { vcc: spare, gnd: gnd } }
  let u: {Side: TestPoint} = TestPoint()
  connect u.p, {Right: x, Left: y}
  connect main.gnd, gnd
}

// --- case: port_map_keys
// Its keys are exactly those of the collection.
use std::units::*
use std::electrical::*
use std::passive::TestPoint

enum Side { Left, Right }
module Main() {
  port x: Net
  port y: Net
  let some: {Side: TestPoint} = TestPoint() { p: {Left: x} } //~ error type.broadcast_keys "missing here: `Right`"
  let more: {["in"]: TestPoint} = TestPoint() { p: {"in": x, "up": y} } //~ error type.broadcast_keys "no key of it"
  let wrong: {Side: TestPoint} = TestPoint() { p: {Left: x, Middle: y} } //~ error name.unresolved
  let list: [TestPoint; 2] = TestPoint() { p: {Left: x, Right: y} } //~ error connect.kind_mismatch
  //~^ error connect.unmatched
  let one = TestPoint() { p: {Left: x} } //~ error connect.kind_mismatch
  //~^ error connect.unmatched
  let used = TestPoint() { p: y }
}

// --- case: comparison
// An operator does not go over a collection; the message says what does.
use std::units::*
use std::electrical::*
use std::passive::Resistor

module Main() {
  port x: Net
  port y: Net
  let r: [Resistor; 2] = Resistor(value: 1kΩ) { a: x, b: y }
  assert r.value >= 900Ω //~ error type.mismatch "`.all(..)` or `.any(..)`"
  assert 2kΩ >= r.value //~ error type.mismatch "`.all(..)` or `.any(..)`"
  assert r.all((e) => e.value >= 900Ω)
}
