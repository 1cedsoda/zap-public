// --- case: ok
// Every patch operation and their order: a preset beats a `default`, a `default` fills what is missing, an
// `override` replaces. The asserts read the settled values.
use std::units::*
use std::electrical::*
use std::passive::{Resistor, Led, LedColor, Diode, TestPoint}

module Channel() {
  port inp: Net
  port o: Net
  let r_fb = Resistor(value: 10kΩ ± 1%) { a: inp, b: o }
  let led = Led(color: Red) { anode: o, cathode: inp }
}
/// A derived module: a preset.
component R1k = Resistor with { value: 1kΩ ± 1% }
/// A derived module: patches of its inside.
module LoudChannel = Channel with { r_fb.value: 22kΩ, led = Diode(v_rrm: 50V) }

module Main() {
  port inp: [Net; 2]
  port o: [Net; 2]
  port aux: Net

  default Resistor(value: 4.7kΩ ± 5%)
  default Resistor(v_rated: >= 50V) where value >= 5kΩ

  let ch: [Channel; 2] = Channel() { inp: inp, o: o }
  let loud = LoudChannel() { inp: inp[0], o: o[0] }
  let r = R1k() { a: aux, b: o[0] }
  let r2 = Resistor() { a: aux, b: o[1] }
  let t1 = TestPoint() { p: aux }
  let t2 = TestPoint()
  connect t1.p, t2.p

  override ch[1].r_fb { value: 12kΩ ± 0.1% }
  override ch[0].led = Diode(v_rrm: 50V)
  override ch[*].led { fitted: false }
  override instances where is Debug { fitted: false }
  override disconnect(t1.p, t2.p) //~ warning override.disconnect

  assert r.value in 0.98kΩ .. 1.02kΩ
  assert r2.value in 4.4kΩ .. 5kΩ
}

// --- case: outer_wins
// Two scopes state a `default` and an `override`: the outer scope wins both.
use std::units::*
use std::electrical::Net
use std::passive::Resistor

module Inner() {
  port a: Net
  port b: Net
  default Resistor(v_rated: 10V)
  let r = Resistor(value: 1kΩ) { a: a, b: b }
  override r { value: 2kΩ }
  assert r.v_rated == 50V
  assert r.value == 3kΩ
}
module Main() {
  port a: Net
  port b: Net
  default Resistor(v_rated: 50V)
  let i = Inner() { a: a, b: b }
  override i.r { value: 3kΩ }
}

// --- case: argument_beats_default
use std::units::*
use std::electrical::Net
use std::passive::Resistor

module Main() {
  port a: Net
  port b: Net
  default Resistor(tolerance: <= 1%)
  let r = Resistor(value: 1kΩ, tolerance: 5%) { a: a, b: b }
  assert r.tolerance == 5%
}

// --- case: must_still_holds
// A patch replaces the stated value, never a must bound of the inside.
use std::units::*
use std::electrical::Net
use std::passive::Resistor

module Inner() {
  port a: Net
  port b: Net
  let r = Resistor(value: 1kΩ) { a: a, b: b }
  r.value in <= 5kΩ
}
module Main() {
  port a: Net
  port b: Net
  let i = Inner() { a: a, b: b }
  override i.r { value: 9kΩ } //~ error field.empty
}

// --- case: no_target
use std::units::*
use std::electrical::Net
use std::passive::{Resistor, TestPoint}

module Main() {
  port a: Net
  port b: Net
  let r = Resistor(value: 1kΩ) { a: a, b: b }
  let t = TestPoint() { p: a }
  let u = TestPoint() { p: b }
  override r_old { value: 2kΩ } //~ error patch.no_target
  override r#place@r { side: bottom } //~ error patch.no_target
  override disconnect(t.p, u.p) //~ error patch.no_target
  override r { colour: 2kΩ } //~ error elab.unknown_arg
}

// --- case: ports
use std::units::*
use std::electrical::Net
use std::passive::{Resistor, Led, LedColor}

module Main() {
  port a: Net
  port b: Net
  let led = Led(color: Red) { anode: a, cathode: b }
  override led = Resistor(value: 1kΩ) //~ error override.ports
}

// --- case: duplicates
use std::units::*
use std::electrical::Net
use std::passive::Resistor

component R1k = Resistor with { value: 1kΩ }
module Main() {
  port a: Net
  port b: Net
  default Resistor(v_rated: 10V)
  default Resistor(v_rated: 20V) //~ error default.ambiguous
  let r = Resistor(value: 1kΩ) { a: a, b: b }
  override r { value: 2kΩ }
  override r { value: 3kΩ } //~ error override.duplicate
  let q = R1k(value: 2kΩ) { a: a, b: b } //~ error param.preset
}

// --- case: out_is_fixed
use std::units::*
use std::electrical::Net

component Ldo() {
  port vout: Net
  out v_out: Voltage = 3.3V ± 2%
}
module Main() {
  net v
  let u = Ldo() { vout: v }
  override u { v_out: 5V } //~ error override.out
}

// --- case: sealed
// Sealed internals need a waiver to be patched.
use std::units::*
use std::electrical::Net
use std::passive::Resistor
use std::design::waive

module Certified() {
  port a: Net
  port b: Net
  sealed let r = Resistor(value: 50Ω) { a: a, b: b }
}
module Main() {
  port a: Net
  port b: Net
  let x = Certified() { a: a, b: b }
  let y = Certified() { a: a, b: b }
  override x.r { value: 49.9Ω } //~ error sealed.patch
  override y.r { value: 49.9Ω }
  waive("sealed.patch", at: y.r, because: "E96 value, same reflection")
}
