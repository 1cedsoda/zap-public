// --- case: unordered
// Statements, declarations and imports in reverse order give the same design.
module Main() {
  connect s.p, b
  let s = TestPoint() {}
  let r = Resistor(value: r0) { a: a, b: b }
  net b
  port a: Net
}
let r0 = 2 * 1kΩ
use std::passive::{Resistor, TestPoint}
use std::electrical::Net
use std::units::*

// --- case: imports
// Every form of `use`: single, list, all, a module by its last segment, relative paths.
use std::units::*
use std::electrical::{Net, Supply}
use std::passive
use ./lib/helper::half
use ./lib/helper

module Main() {
  port a: Net is Supply
  port b: Net
  let r = passive::Resistor(value: half(2kΩ)) { a: a, b: b }
  let q = passive::Resistor(value: helper::half(4kΩ)) { a: a, b: b }
}
// --- file: lib/helper.zap
use std::units::*
use ../lib/base::two

fn half(r: Resistance) -> Resistance { r / two }
// --- file: lib/base.zap
let two = 2

// --- case: unresolved
use std::passive::Resitor //~ error name.unresolved
use std::electrical::Net

module Main() {
  port a: Net
  connect a, gnd //~ error name.unresolved
}

// --- case: duplicate
use std::electrical::Net

module Main() {
  net a
  net a //~ error name.duplicate
}

// --- case: shadowing
// An inner scope may use a name of an outer one: the parameter `r0` hides the constant.
use std::units::*

let r0 = 1kΩ
fn twice(r0: Resistance) -> Resistance { 2 * r0 }
module Main() {
  assert twice(3kΩ) == 6kΩ
}

// --- case: import_cycle
use ./other::b //~ error name.import_cycle

let a = b
// --- file: other.zap
use ./case::a

let b = 1

// --- case: value_cycle
use std::units::*

let x = y + 1V //~ error elab.cycle
let y = x

// --- case: out_before_let
// An `out` reads what is declared after it, over other names as well, whatever it is.
use std::units::*
use std::geometry::*

module Case(post: Length = 5mm) {
  out at: Point3 = (0mm, 0mm, top)
  out high: Length = top
  out label: String = name
  out all: [Length] = [top, wall]

  let top = post + wall
  let wall = 2mm
  let name = "case"
}
module Main() {
  let case = Case()
  let other = Case(post: 1mm)
  assert case.high == 7mm
  assert case.label == "case"
  assert case.all[0] == 7mm
  assert other.all[0] + other.all[1] == 5mm
}

// --- case: value_cycle_in_a_module
use std::units::*
use std::geometry::*

module Main() {
  out at: Point3 = to //~ error elab.cycle "`at` needs itself: over `to`, `via`"
  let to = via
  let via = at

  let x = y + 1V //~ error elab.cycle "`x` needs itself: over `y`"
  let y = x

  let own = own + 1 //~ error elab.cycle "`own` needs itself"
}

// --- case: index_outside
let i = index //~ error name.unresolved

// --- case: hygiene
// Nets and instances of a child are not visible to its parent; ports, parameters and outs are.
use std::units::*
use std::electrical::Net
use std::passive::Resistor

module Pair() {
  port a: Net
  port b: Net
  net mid
  let r1 = Resistor(value: 1kΩ) { a: a, b: mid }
  let r2 = Resistor(value: 1kΩ) { a: mid, b: b }
}

module Main() {
  port a: Net
  port b: Net
  let p = Pair() { a: a, b: b }
  connect p.mid, a //~ error type.unknown_member
}

// --- case: anonymous_instance
use std::units::*
use std::passive::Resistor

let v = Resistor(value: 1kΩ).value //~ error elab.anonymous_instance

// --- case: ambiguous
// Two wildcard imports may bring the same name; only its use is an error. A listed import wins over a wildcard.
use std::layout::*
use std::schematic::*
use std::passive::*
use std::relations::near

let a = place //~ error name.ambiguous
let b = near
