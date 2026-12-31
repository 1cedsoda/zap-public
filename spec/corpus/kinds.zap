// --- case: ok
// Kernel kinds, std kinds and a kind of the project.
use std::units::*
use std::electrical::Net
use std::passive::Resistor

kind fixture: facets: [circuit, layout], net: Net, body: design

component Lamp() {
  port a: Net
  port b: Net
}
fixture Bench() {
  port a: Net
  port b: Net
  let l = Lamp() { a: a, b: b }
}
board Main() {
  net x
  net y
  let f = Bench() { a: x, b: y }
  let r = Resistor(value: 1kΩ) { a: x, b: y }
}

// --- case: component_children
use std::units::*
use std::electrical::Net
use std::passive::Resistor

component Lamp() {
  port a: Net
  port b: Net
  let r = Resistor(value: 1kΩ) { a: a, b: b } //~ error kind.component_children
}

// --- case: unknown_kind
use std::electrical::Net
gadget Lamp() { port a: Net } //~ error kind.unknown

// --- case: excluded_facet
// A `package` has no circuit: a net in it has no facet to live in.
use std::electrical::Net
package Land() -> [layout, body] {
  net a //~ error kind.facet
}

// --- case: unknown_property
kind gizmo: facets: [layout], colour: 3 //~ error kind.property

// --- case: module_parameter
// A module-typed parameter with a structural signature; `port ..inner` takes over its ports.
use std::units::*
use std::electrical::Net
use std::passive::{Resistor, TestPoint}

module Probed(inner: module(ports: [a: Net, b: Net])) {
  port ..inner
  let dut = inner() { a: a, b: b }
  let tp = TestPoint() { p: a }
}
module Main() {
  port x: Net
  port y: Net
  let p = Probed(inner: Resistor(value: 1kΩ)) { a: x, b: y }
}

// --- case: module_signature
use std::electrical::Net
use std::passive::TestPoint

module Probed(inner: module(ports: [a: Net, b: Net])) {
  port ..inner
  let dut = inner() { a: a, b: b }
}
module Main() {
  port x: Net
  let p = Probed(inner: TestPoint()) { a: x, b: nc } //~ error kind.signature
}
