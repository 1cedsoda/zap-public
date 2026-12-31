// --- case: ok
// Inheritance by struct update, a root with arguments, patches on the root, a panel, a campaign.
use std::units::*
use std::electrical::Net
use std::build::*
use std::production::*
use std::supply::*
use std::fab::*
use std::passive::{Resistor, TestPoint}

enum Edition { Base, Pro }

board Main(edition: Edition = Base) {
  net a
  net b
  let r = Resistor(value: 1kΩ) { a: a, b: b }
  let tp: [TestPoint; if edition == Pro then 2 else 1] = TestPoint() { p: a }
}
panel Array(of: [module], array: (Int, Int)) {
  let board: {(Int, Int): module} = of[rem(index[0], of.len)]()
}
context Default {
  root: Main()
  target: JlcpcbStandard2L
  quantity: 10 | 30
  stages: [fab(Jlcpcb), smt(Jlcpcb, side: top)]
  designators: Designators { print: scope(of: board, policy: path_order), assembly: same_as(print) }
  override r { value: 2.2kΩ }
  override tp[0] { fitted: false }
}
context Series extends Default {
  root: Main(edition: Pro)
  quantity: 1000
  base: release("v2.3")
  allow: Sourcing
  let bottom_parts = [tp[1]]
  stages: [fab(Jlcpcb), smt(Jlcpcb, parts: all - bottom_parts), hand(InHouse, parts: bottom_parts)]
}
let spring = campaign([Default, Series])

// --- case: facts
// A context states facts as the root does; those of the context it extends count too.
use std::units::*
use std::build::*
use std::design::{waive, note}
use std::passive::Resistor
module Main() {
  net a
  net b
  let r = Resistor(value: 1kΩ .. 2kΩ) { a: a, b: b }
  assert r.value <= 1.5kΩ
}
context Base {
  root: Main()
  waive("assert.undecided", because: "selection decides the value")
  waive("net.merged", at: r, because: "nothing is joined") //~ warning waive.unused
}
context Default extends Base {
  note(r, "check the value after the first prototype")
}

// --- case: fields
use std::build::*
use std::electrical::Net
module Main() { net a }
context Default {
  root: Main()
  colour: 3 //~ error type.unknown_field
}

// --- case: root_missing
context Default { //~ error type.missing_field
  language: en
}

// --- case: patch_target
use std::units::*
use std::electrical::Net
use std::passive::Resistor
module Main() {
  net a
  let r = Resistor(value: 1kΩ) { a: a, b: a }
}
context Default {
  root: Main()
  override main.r { value: 2kΩ } //~ error patch.no_target
}

// --- case: not_fitted
// A part that is not fitted keeps its place in the netlist and provides nothing: the bus loses its pull-up.
use std::electrical::*
use std::units::*
use std::design::purpose
use std::passive::Resistor

component Dev() { port d: Net is OpenDrain }
module Main() {
  net v is Supply
  net d //~ warning erc.obligation
  let a = Dev() { d: d }
  let b = Dev() { d: d }
  let r = Resistor(value: 10kΩ) { a: v, b: d }
  purpose(r, PullUp(d))
}
context Default {
  root: Main()
  override r { fitted: false }
}

// --- case: extends_cycle
use std::electrical::Net
module Main() { net a }
context Default extends Other { root: Main() } //~ error elab.cycle
context Other extends Default {}

// --- case: fitted
// A module that is not fitted leaves out every component in it, and a later patch can put one back. The netlist stays.
use std::units::*
use std::electrical::Net
use std::passive::{Resistor, TestPoint}
use std::build::*
use std::production::*

module Filter() {
  port a: Net
  port b: Net
  let r = Resistor(value: 1kΩ) { a: a, b: b }
  let s = Resistor(value: 2kΩ) { a: a, b: b }
  let tp = TestPoint() { p: b }
}
module Main() {
  net a
  net b
  let x = Filter() { a: a, b: b }
  let y = Filter() { a: a, b: b }
  let z = Resistor(value: 3kΩ) { a: a, b: b }
}
context Default {
  root: Main()
  override x { fitted: false }
  override y.tp { fitted: false }
  stages: [fab(Jlcpcb), smt(Jlcpcb), hand(InHouse, parts: [x, y.tp])]
}
/// The child's patches win over the ones it takes on, and a patch on a part over one on the module around it.
context Bench extends Default {
  override x { fitted: true }
  override x.r { fitted: false }
  override y { fitted: false }
}

// --- case: asserts_of_variants
// What is not fitted requires nothing, whether a patch says so of the module or of each part in it. The design around it,
// and a module with a part that is put back, still have their asserts.
use std::units::*
use std::electrical::Net
use std::passive::{Resistor, TestPoint}
use std::build::*

module Limited(limit: Resistance) {
  port a: Net
  let r = Resistor(value: 1kΩ) { a: a, b: nc }
  let tp = TestPoint() { p: a }
  out value: Resistance = r.value
  assert r.value <= limit //~ error assert.failed
}
module Main() {
  net a
  let whole = Limited(limit: 1Ω) { a: a }
  let each = Limited(limit: 2Ω) { a: a }
  let back = Limited(limit: 3Ω) { a: a }
  assert whole.value <= 4Ω //~ error assert.failed
}
context Default {
  root: Main()
  override [whole, each.r, each.tp, back] { fitted: false }
  override back.tp { fitted: true }
}
// --- case: nothing_to_fit
// Only components are fitted.
use std::electrical::Net
use std::build::*
module Empty() { port a: Net = nc }
module Main() {
  net a
  let e = Empty() { a: a }
}
context Default {
  root: Main()
  override e { fitted: false } //~ error patch.no_target
}

// --- case: reads_design
// A context is known before the design is, so it cannot ask what the design settles to.
use std::units::*
use std::electrical::Net
use std::passive::Resistor
use std::build::*
module Main() {
  net a
  let r = Resistor(value: 1kΩ) { a: a, b: a }
}
context Default {
  root: Main()
  quantity: if r.value > 2kΩ then 10 else 20 //~ error phase.too_late
}

// --- case: other_names
// A `let` that only names something is one more name for it, in a context too: a member of a bundle, a part, a part in a block.
use std::units::*
use std::electrical::Net
use std::iface::I2C
use std::design::*
use std::production::*
use std::passive::Resistor

module Pair() {
  port a: Net
  port b: Net
  let r = Resistor(value: 1kΩ) { a: a, b: b }
  let same = r
}
module Main() {
  net x
  net y
  let bus = I2C { sda: x, scl: y }
  let I2C { sda, scl: clock, .. } = bus
  let r = Resistor(value: 1kΩ) { a: sda, b: clock }
  let s: [Resistor; 2] = Resistor(value: 1kΩ) { a: sda, b: clock }
  let p = Pair() { a: sda, b: clock }
  let part = r
  let (one, two) = (part, s[0])
  let last = [s[1]]
}
context Default {
  root: Main()
  stages: [
    fab(Jlcpcb),
    smt(Jlcpcb, parts: [one, two, p.same] + last),
    test(InHouse, probes: [sda, part.b]),
  ]
  waive("erc.obligation", at: sda, because: "the pull-ups are on the other board")
  waive("erc.obligation", at: clock, because: "the pull-ups are on the other board")
  designate(part, "R7")
}

// --- case: other_names_worked_out
// What a `let` chooses or a function finds is known only once the design is built.
use std::units::*
use std::electrical::Net
use std::design::*
use std::production::*
use std::passive::Resistor

module Main(swap: Bool = false) {
  net a
  net b
  let r = Resistor(value: 1kΩ) { a: a, b: b }
  let s = Resistor(value: 1kΩ) { a: a, b: b }
  let chosen = if swap then s else r
  let (first, _) = if swap then (s, r) else (r, s)
  let both = [r, s].map((x) => x)
  let again = chosen
}
context Default {
  root: Main()
  stages: [
    fab(Jlcpcb),
    smt(Jlcpcb),
    test(InHouse, probes: [chosen.a]), //~ error phase.too_late
  ]
  designate(first, "R7") //~ error phase.too_late
  note(both, "matched") //~ error phase.too_late
  allow(again, Frozen) //~ error phase.too_late
}
// --- case: when
// What a design has depends on the parameters of its root: a context gives them, it adds nothing itself.
use std::units::*
use std::electrical::Net
use std::passive::Resistor
use std::build::*
module Main(terminated: Bool = false) {
  net a
  net b
  when terminated { let r = Resistor(value: 1kΩ) { a: a, b: b } }
}
context Default {
  root: Main(terminated: true)
  when exists(instances where Resistor) { //~ error kind.body
    let r2 = Resistor(value: 1kΩ)
  }
}
