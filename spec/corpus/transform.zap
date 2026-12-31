// --- case: ok
// The three selector forms and a reusable transformer; created objects get derived paths.
use std::units::*
use std::electrical::*
use std::passive::{Resistor, Capacitor}

component Amp() {
  port vdd: Net is Supply
  port gnd: Net is Return
  port sig: Net is Signal
}
/// Adds a decoupling capacitor to every supply pin.
fn decouple(ic: Instance) -> Fragment {
  for p in pins of ic where is Supply {
    let c[p.name] = Capacitor(value: 100nF ± 10%) { a: p, b: ic.gnd }
    purpose_of(c[p.name], p)
  }
}
fn purpose_of(c: Instance, p: Pin) -> Fragment { near(c, p, max: 3mm) }
/// A 22 Ω series resistor at every signal port.
fn hardened(f: Fragment) -> Fragment {
  f.replace(Capacitor, (c) => c with { v_rated: >= 10V })
    .insert_series(ports where is Signal, Resistor(value: 22Ω ± 5%))
}
use std::relations::near

module Main() {
  port v: Net
  port g: Net
  port s: Net
  let u = Amp() { vdd: v, gnd: g, sig: s }
  transform instances where has_port(self, Net): (ic) => { ic; decouple(ic) }
  transform Capacitor where value >= 1nF: (c) => c with { v_rated: >= 6.3V }
  transform all: hardened
}
use std::check::has_port

// --- case: unmatched
// A transform that drops a connected part leaves its ports open.
use std::units::*
use std::electrical::Net
use std::passive::{Resistor, TestPoint}

module Main() {
  port a: Net
  port b: Net
  let r = Resistor(value: 1kΩ) { a: a, b: b }
  transform Resistor: (r) => { let t = TestPoint() } //~ error transform.unmatched
}

// --- case: not_a_function
use std::units::*
use std::passive::Resistor
module Main() {
  transform Resistor: 3V //~ error type.mismatch
}

// --- case: overlap
// Two transforms of one scope with common matches: legal, their order is the source order.
use std::units::*
use std::electrical::Net
use std::passive::Resistor

module Main() {
  port a: Net
  port b: Net
  let r = Resistor() { a: a, b: b }
  transform Resistor: (r) => r with { value: 1kΩ }
  transform Resistor: (r) => r with { value: 2kΩ } //~ warning transform.overlap
  assert r.value == 2kΩ
}
