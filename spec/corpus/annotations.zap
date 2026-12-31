// --- case: ok
use std::units::*
use std::electrical::Net
use std::design::*
use std::passive::{Resistor, TestPoint}

module Main() {
  port a: Net
  port b: Net
  let r = Resistor(value: 1kΩ .. 2kΩ) { a: a, b: b }
  assert r.value <= 1.5kΩ
  waive("assert.undecided", because: "selection decides the value", by: "charlie", until: 2099-12-31)
  note(r, "check the value after the first prototype")
  todo(a, "measure the inrush current", who: "charlie", due: 2027-01-15)
  designate(r, "R7")
  maturity(draft, at: r)
  market(nrnd, at: r, because: "ds page 1")
  allow(r, Frozen)
}

// --- case: waive_unused
use std::electrical::Net
use std::design::waive
module Main() {
  net a
  waive("net.merged", at: a, because: "joined on purpose") //~ warning waive.unused
}

// --- case: waive_expired
use std::electrical::*
use std::units::*
use std::design::waive
module Main() {
  net v { voltage: 1V .. 2V }
  assert v.voltage >= 1.5V //~ warning assert.undecided
  waive("assert.undecided", because: "prototype", until: 2020-01-01) //~ warning waive.expired
}

// --- case: no_reason
use std::design::waive
module Main() {
  waive("net.merged") //~ error elab.missing_arg
}

// --- case: unknown_subject
use std::design::*
module Main() {
  note(nowhere, "x") //~ error name.unresolved
  todo(3, "x") //~ error type.mismatch
}

// --- case: purpose
// A purpose is checked against the part's connections and meets the obligation of a meaning.
use std::units::*
use std::electrical::*
use std::design::*
use std::passive::Resistor

component Dev() { port d: Net is OpenDrain }
module Main() {
  net v is Supply
  net bus
  net other
  let a = Dev() { d: bus }
  let b = Dev() { d: bus }
  let r = Resistor(value: 10kΩ) { a: v, b: bus }
  purpose(r, PullUp(bus))
  let q = Resistor(value: 10kΩ) { a: v, b: bus }
  purpose(q, PullUp(other)) //~ error erc.purpose
}

// --- case: implicit
// A part that only looks like a pull-up does not meet the obligation silently.
use std::units::*
use std::electrical::*
use std::passive::Resistor

component Dev() { port d: Net is OpenDrain }
module Main() {
  net v is Supply
  net bus
  let a = Dev() { d: bus }
  let b = Dev() { d: bus }
  let r = Resistor(value: 10kΩ) { a: v, b: bus } //~ warning erc.obligation_implicit
}

// --- case: own_obligation
// A project's meaning states an obligation of its own with `needs`.
use std::electrical::*
use std::design::needs

meaning Guarded: Signal { needs(self, Termination) }
module Main() {
  net s is Guarded //~ warning erc.obligation
  let a = Dev() { d: s }
  let b = Dev() { d: s }
}
component Dev() { port d: Net }
