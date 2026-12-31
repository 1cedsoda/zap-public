// --- case: three_places
// The same net stated in a port block, in a net body and with `connect` (n-ary, order free).
use std::units::*
use std::electrical::*
use std::passive::{Resistor, TestPoint}

module Main() {
  port vin: Net
  net gnd is Return { r.b, t1.p }
  let r = Resistor(value: 1kΩ) { a: vin }
  let t1 = TestPoint()
  let t2 = TestPoint()
  let t3 = TestPoint()
  connect t3.p, gnd, t2.p
}

// --- case: net_body
// A net body mixes field bounds and members; the colon tells them apart.
use std::units::*
use std::electrical::*
use std::passive::Resistor

module Main() {
  port gnd: Net
  net v3 is Supply { voltage: 3.3V ± 3%, current: <= 1A, r.a }
  let r = Resistor(value: 1kΩ) { b: gnd }
  assert v3.voltage in 3.2V .. 3.4V
}

// --- case: net_body_field
use std::units::*
use std::electrical::Net
module Main() {
  net v3 { volts: 3.3V } //~ error type.unknown_member
}

// --- case: naming
// Names come from the scope of the lowest level, ties by path order.
use std::units::*
use std::electrical::Net
use std::passive::{Resistor, TestPoint}

module Pair() {
  port a: Net
  port b: Net
  net mid
  let r1 = Resistor(value: 1kΩ) { a: a, b: mid }
  let r2 = Resistor(value: 1kΩ) { a: mid, b: b }
}
module Main() {
  port vin: Net
  net x
  net gnd
  let p = Pair() { a: vin, b: x }
  let q = Pair() { a: x, b: gnd }
  let tp = TestPoint() { p: gnd }
  let s = Resistor(value: 1kΩ) { b: gnd }
  let t = TestPoint() { p: s.a }
}

// --- case: merged
// Two named nets of one scope joined without a direct `connect`.
use std::units::*
use std::electrical::Net
use std::passive::{Resistor, TestPoint}

module Main() {
  port vin: Net
  net a
  net b //~ warning net.merged
  let r = Resistor(value: 1kΩ) { a: vin, b: a }
  let t = TestPoint() { p: a }
  connect t.p, b
}

// --- case: alias
// A direct `connect` of two named nets declares the merge.
use std::units::*
use std::electrical::Net
use std::passive::Resistor

module Main() {
  port vbus: Net
  net v5
  net gnd
  connect v5, vbus
  let r = Resistor(value: 1kΩ) { a: v5, b: gnd }
}

// --- case: kind_mismatch
use std::electrical::Net
use std::iface::I2C

module Main() {
  net a
  let bus = I2C {}
  connect a, bus //~ error connect.kind_mismatch
}

// --- case: one_operand
use std::electrical::Net
module Main() {
  net a
  connect a //~ error syntax.unexpected_token
}

// --- case: gnd_is_not_global
// A net called `gnd` connects to nothing by its name.
use std::units::*
use std::electrical::Net
use std::passive::Resistor

module Half() {
  port p: Net
  net gnd
  let r = Resistor(value: 1kΩ) { a: p, b: gnd }
}
module Main() {
  port vin: Net
  net gnd
  let h = Half() { p: vin }
  let r = Resistor(value: 1kΩ) { a: vin, b: gnd }
}

// --- case: other_medium
// The kernel knows no electricity: a heat path is a net of another kind, and the two never join.
use std::units::*
use std::electrical::Net
use std::thermal::Heat

component Pad() { port hot: Heat; port cold: Heat }
module Main() {
  net air: Heat { temperature: <= 330K }
  net v
  let p = Pad() { hot: junction, cold: air }
  net junction: Heat
  connect v, air //~ error connect.kind_mismatch
}
