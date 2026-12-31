// --- case: ok
// Stages, layered supply and a quote provider's rules.
use std::units::*
use std::electrical::Net
use std::production::*
use std::supply::*
use std::passive::{Resistor, TestPoint}

module Main() {
  net a
  let r = Resistor(value: 1kΩ) { a: a, b: a }
  let t = TestPoint() { p: a }
}
quote EmsBerlin for smt {
  setup: 180EUR
  per_unique_part: 2.5EUR
  per_joint: 0.012EUR .. 0.018EUR
  stencil: if sides == 1 then 45EUR else 80EUR
  minimum: 250EUR
}
context Default {
  root: Main()
  quantity: 10 | 50
  rates: {"EUR": 1.08}
  libraries: [project, generic]
  supply: [shelf("lab-berlin"), jlcpcb_private("account-main"), jlcpcb, distributors([Lcsc, Mouser])]
  selection: Selection { distributors: [Jlcpcb], fees: {"jlcpcb.library=extended": 3.07USD} }
  stages: [
    fab(Jlcpcb, panel: provider),
    smt(Custom(name: "EmsBerlin"), parts: all - [t], stock: layers([jlcpcb])),
    hand(InHouse, parts: [t], stock: layers([shelf("lab-berlin")]), per_joint: 0.15EUR),
    ship("Berlin"),
  ]
}

// --- case: sets_of_parts
// Whatever names parts names them in the same way wherever a set of them is asked for: module names, parts, collections at
// any depth and the members of every element, in the stage itself and in a `let` of the context.
use std::units::*
use std::electrical::Net
use std::production::*
use std::passive::{Capacitor, Resistor, TestPoint}

module Channel() {
  port a: Net
  port b: Net
  let r: [Resistor; 2] = Resistor(value: 1kΩ) { a: a, b: b }
  let c_amp = Capacitor(value: 100nF) { a: a, b: b }
  let t = TestPoint() { p: a }
}
module Main() {
  net a
  net b
  let ch: [Channel; 2] = Channel() { a: a, b: b }
}
context Default {
  root: Main()
  stages: [smt(Jlcpcb, parts: Resistor + Capacitor), hand(InHouse, parts: TestPoint)]
}
context Lists {
  root: Main()
  stages: [smt(Jlcpcb, parts: [Resistor, ch.c_amp]), hand(InHouse, parts: [ch[0].t, [ch[1].t]])]
}
context Members {
  root: Main()
  stages: [smt(Jlcpcb, parts: all - ch.c_amp - ch.r[0]), hand(InHouse, parts: ch.c_amp + ch.r[0])]
}
context Named {
  root: Main()
  let by_hand = ch.t + ch[1].c_amp
  let second = ch[1].r
  override second { value: 2kΩ }
  stages: [smt(Jlcpcb, parts: all - by_hand), hand(InHouse, parts: by_hand)]
}
context Unfitted {
  root: Main()
  override [ch.t, ch[1].c_amp] { fitted: false }
  stages: [smt(Jlcpcb, parts: all)]
}

// --- case: sets_of_parts_wrong
// A name that is no part is said where it stands, also in a `let`; outside of a context there is no root to name.
use std::units::*
use std::electrical::Net
use std::production::*
use std::passive::{Resistor, TestPoint}

let outside = [r, t] //~ error name.unresolved "`r` is not declared here"
//~^ error name.unresolved "`t` is not declared here"

module Main() {
  net a
  let r = Resistor(value: 1kΩ) { a: a, b: a }
  let t = TestPoint() { p: a }
}
context Default {
  root: Main()
  let gone = [r, nothing] //~ error name.unresolved
  let missing = r.nothing //~ error type.unknown_member
  let nets_and_parts = nets - Resistor //~ error type.mismatch
  stages: [smt(Jlcpcb, parts: r + t)]
}
// --- case: stage_assignment
// Every fitted part belongs to exactly one assembly stage. Bare copper is made with the board and needs none, unless a
// part to buy is named for it.
use std::units::*
use std::electrical::Net
use std::parts::PartId
use std::package::*
use std::package::hole::TestPad
use std::production::*
use std::passive::{Resistor, TestPoint}

module Main() {
  net a
  let r = Resistor(value: 1kΩ) { a: a, b: a } //~ error stage.double
  let t = TestPoint() { p: a } //~ error stage.unassigned
  let bare = TestPoint(package: Custom(TestPad())) { p: a }
  let magnet = Magnet() { p: a } //~ error stage.unassigned
}
component Magnet(
  package: Package = Custom(TestPad()),
  part: PartId = PartId { manufacturer: "Acme", mpn: "M-1" },
) {
  port p: Net
}
context Default {
  root: Main()
  stages: [smt(Jlcpcb, parts: [r]), hand(InHouse, parts: [r])]
}

// --- case: test_stages
// The bare board is touched from both sides, the finished one from below and at two pins that the stage names.
use std::units::*
use std::electrical::Net
use std::layers::Side
use std::production::*
use std::passive::{Resistor, TestPoint}

module Main() {
  net a
  net b
  let r = Resistor(value: 1kΩ) { a: a, b: b }
  let t = TestPoint() { p: a }
}
context Default {
  root: Main()
  stages: [
    fab(Jlcpcb),
    test(Jlcpcb),
    smt(Jlcpcb),
    test(InHouse, side: bottom, probes: [r.b, a], min_pad: 0.5mm, pitch: 1.9mm),
  ]
}

// --- case: stage_target
// A board is checked against the limits of who makes it.
use std::fab::*
use std::production::*

module Main() { }
context Default {
  root: Main()
  target: JlcpcbStandard2L //~ error stage.target "`Pcbway` makes the boards"
  stages: [fab(Pcbway)]
}

// --- case: stage_target_twice
use std::fab::*
use std::production::*

module Main() { }
context Default {
  root: Main()
  target: JlcpcbStandard2L //~ error stage.target "the stage `fab` states the profile `JlcpcbStandard4L`"
  stages: [fab(Jlcpcb, target: JlcpcbStandard4L)]
}

// --- case: stage_target_in_house
// A changed copy keeps its maker; who has other limits says so.
use std::units::*
use std::fab::*
use std::production::*

module Main() { }
let Ours = FabProfile { ..JlcpcbStandard2L, min_track: 0.3mm }
context Default {
  root: Main()
  target: Ours //~ error stage.target
  stages: [fab(InHouse)]
}

// --- case: stage_target_own
use std::units::*
use std::fab::*
use std::production::*

module Main() { }
let Ours = FabProfile { ..JlcpcbStandard2L, min_track: 0.3mm, maker: InHouse }
context Default {
  root: Main()
  target: Ours
  stages: [fab(InHouse)]
}

// --- case: stage_parts_in_modules
// A stage counts components: what is taken out of `all` by name or with its module stays out.
use std::units::*
use std::electrical::Net
use std::production::*
use std::passive::{Resistor, TestPoint}

module Tap() {
  port a: Net
  let r = Resistor(value: 1kΩ) { a: a, b: a }
  let t = TestPoint() { p: a }
}
module Main() {
  net a
  let tap: [Tap; 2] = Tap() { a: a }
  let whole = Tap() { a: a }
}
context Default {
  root: Main()
  stages: [
    smt(Jlcpcb, parts: all - [tap[0].t, tap[1].t, whole]),
    hand(InHouse, parts: [tap[0].t, tap[1].t, whole]),
  ]
}

// --- case: library_layers
// A part of the project takes the place of the one of std with the same part number, also inside a block. It says where
// the two do not agree on the pins.
use std::units::*
use std::electrical::*
use std::package::*
use std::parts::{Ap2112k33, Bzx84c3v3, PartId}

component Ldo( //~ warning library.pins "`vout` is on pad 4, there on pad 5"
  part: PartId = PartId { manufacturer: "Diodes Incorporated", mpn: "ap2112k-3.3trg1", datasheet: "", source: Unverified },
  package: Package = Sot23(5),
  pads: {Pin: PadId} = {vin: 1, gnd: 2, en: 3, vout: 4},
  unconnected: PadId = 5,
) {
  port vin: Net
  port vout: Net
  port gnd: Net
  port en: Net
}
/// Without a cathode it is no replacement.
component Clamp( //~ warning library.pins "lacks `cathode`"
  part: PartId = PartId { manufacturer: "onsemi", mpn: "BZX84C3V3LT1G", datasheet: "", source: Unverified },
  package: Package = Sot23(3),
  pads: {Pin: PadId} = {anode: 1},
) {
  port anode: Net
}
module Rail() {
  port vin: Net
  port vout: Net
  port gnd: Net
  let ldo = Ap2112k33() { vin: vin, vout: vout, gnd: gnd, en: vin }
}
module Main() {
  net vin
  net vout
  net gnd
  let rail = Rail() { vin: vin, vout: vout, gnd: gnd }
  let z = Bzx84c3v3() { cathode: vout, anode: gnd }
}
// --- case: quote_field
use std::units::*
quote Shop for fab {
  setups: 180EUR //~ error type.unknown_field
}

// --- case: designator_twice
use std::electrical::Net
use std::design::designate
use std::passive::TestPoint
module Main() {
  net a
  let t = TestPoint() { p: a }
  let u = TestPoint() { p: a }
  designate(t, "TP1")
  designate(u, "TP1") //~ error designator.duplicate
}

// --- case: no_quantity
use std::electrical::Net
module Main() { net a }
context Default {
  root: Main()
  quantity: 0 //~ error quote.no_quantity
}

// --- case: designator_rule
// A numbering of the project's own: the function gets the part and the number `path_order` would give it.
use std::build::*
use std::electrical::Net
use std::passive::TestPoint
module Main() {
  net a
  let t = TestPoint() { p: a }
  let u = TestPoint() { p: a }
}
context Default {
  root: Main()
  designators: Designators { print: scope(of: board, policy: by((part, n) => "X{100 + n}")) }
}

// --- case: designator_rule_twice
use std::build::*
use std::electrical::Net
use std::passive::TestPoint
module Main() {
  net a
  let t = TestPoint() { p: a }
  let u = TestPoint() { p: a } //~ error designator.duplicate
}
context Default {
  root: Main()
  designators: Designators { print: scope(of: board, policy: by((part, n) => "X1")) }
}

// --- case: release
// A release takes no drafts. What a part says of itself holds wherever it is used, and nobody has to say anything.
use std::design::*
use std::electrical::Net
use std::package::*
use std::units::*

component Sensor(package: Package = Chip(I0402)) {
  port a: Net
  port b: Net
  maturity(draft) //~ error release.maturity "`s` is a draft"
}
component Old(package: Package = Chip(I0402)) {
  port a: Net
  port b: Net
  maturity(obsolete) //~ error release.maturity "`o` is obsolete"
}
component Known(package: Package = Chip(I0402)) {
  port a: Net
  port b: Net
  maturity(released)
}
component Silent(package: Package = Chip(I0402)) {
  port a: Net
  port b: Net
}
module Main() {
  net a
  net b
  let s = Sensor() { a: a, b: b }
  let spare = Sensor() { a: a, b: b }
  let o = Old() { a: a, b: b }
  let k = Known() { a: a, b: b }
  let x = Silent() { a: a, b: b }
  let y = Known() { a: a, b: b }
  maturity(draft, at: y) //~ error release.maturity "`y` is a draft"
}
context Default {
  root: Main()
  release: true //~ info release.unstated "`Main`, `Silent`"
  override spare { fitted: false }
}

// --- case: release_of_the_design
use std::design::maturity
module Main() { }
context Default {
  root: Main()
  release: true
  maturity(draft) //~ error release.maturity "the design is a draft"
}

// --- case: provenance
// Where a part, its land pattern and its symbol come from. Nothing of it changes the design.
use std::design::*
use std::electrical::Net
use std::package::*
use std::symbol::*
use std::units::*

package Land() -> [layout] {
  pad("1", shape: rect(1mm, 1mm), at: (-1mm, 0mm))
  pad("2", shape: rect(1mm, 1mm), at: (1mm, 0mm))
  provenance(source: "kicad", id: "Fuse:F_1", url: "https://example.org/F_1", licence: "CC-BY-SA-4.0", fetched: 2026-12-28, hash: "sha256:00")
}
symbol Drawing() -> [schematic] {
  pin_anchor("a", at: (-5.08mm, 0mm), edge: left)
  pin_anchor("b", at: (5.08mm, 0mm), edge: right)
  provenance(source: "kicad", id: "Device:Fuse", url: "https://example.org/Fuse", licence: "CC-BY-SA-4.0", fetched: 2026-12-28, hash: "sha256:01", status: checked)
}
component Fuse(package: Package = Custom(Land()), symbol: Symbol = Custom(Drawing())) {
  port a: Net
  port b: Net
  provenance(
    source: "kicad", id: "Device:Fuse", url: "https://example.org/Fuse", licence: "CC-BY-SA-4.0", fetched: 2026-12-28,
    hash: "sha256:01", status: verified { by: "charlie", on: 2026-12-28 },
  )
}
module Main() {
  net a
  net b
  let f = Fuse() { a: a, b: b }
}
// --- case: limits
// Where the limits of a part come from. Its rules are its `require` and `provide`; this only says who read them where.
use std::design::*
use std::electrical::*
use std::units::*

component Regulator() {
  port vin: Net is SupplyIn
  port gnd: Net is Return
  require(vin, voltage: <= 6V, level: abs_max, because: "ds page 4")
  limits(datasheet("ds page 4"))
}
component Taken() {
  port a: Net
  limits(unknown)
}
module Main() {
  net rail is Supply //~ warning erc.obligation
  net gnd is Return
  let u = Regulator() { vin: rail, gnd: gnd }
  let t = Taken() { a: rail }
  limits(catalogue("LCSC C1, page of the offer"), at: t)
  limits("ds page 4", at: t) //~ error type.mismatch
  // A source that is not named is no source.
  limits(datasheet, at: t) //~ error elab.missing_arg
  limits(catalogue(), at: t) //~ error elab.missing_arg
}
// --- case: no_release
// A draft may be built as long as nobody calls it a release.
use std::design::maturity
module Main() {
  maturity(draft)
}
