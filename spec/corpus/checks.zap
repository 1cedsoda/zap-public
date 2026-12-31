// --- case: ok
// A rule as a module: queries, `provided` and `requirements`, a finding with labels and a hint.
use std::units::*
use std::electrical::*
use std::check::*
use std::i18n::tr
use std::passive::Resistor

check Range for electrical {
  for n in nets, f in n.fields {
    let carried = provided(n, f)
    for req in requirements(n, f) {
      if not (carried.set in req.set) {
        finding(error, "house.range",
          at: req.point,
          message: tr("msg.range", point: req.point, name: n),
          labels: carried.by.map((p) => (p.stated, tr("msg.provides", set: p.set))),
          hint: "change the source")
      }
    }
  }
}
module Main() {
  net a
  net b
  let r = Resistor(value: 1kΩ) { a: a, b: b }
}

// --- case: finding
// A house rule reports at its subject and is waived like any finding.
use std::units::*
use std::electrical::Net
use std::check::*
use std::design::waive
use std::passive::Resistor

check NoSmallResistors for electrical {
  for r in Resistor where value < 10Ω {
    finding(warning, "house.small", at: r, message: "{r}: too small")
  }
}
module Main() { //~ warning drc.unrouted
  net a
  net b
  let r1 = Resistor(value: 1Ω) { a: a, b: b } //~ warning house.small
  let r2 = Resistor(value: 1Ω) { a: a, b: b }
  waive("house.small", at: r2, because: "current shunt")
}

// --- case: finding_outside
use std::electrical::Net
use std::check::*
module Main() {
  net a
  finding(error, "house.rule", at: a) //~ error kind.body
}

// --- case: unknown_subject
check Nothing for aesthetic {} //~ error kind.subject

// --- case: pairs
// Rules over pairs: of parts, and of copper closer than a distance. `target` is the context's.
use std::units::*
use std::electrical::*
use std::check::*
use std::fab::*
use std::geometry::distance
use std::i18n::text
use std::passive::TestPoint

check Spacing(target: FabProfile = JlcpcbStandard2L) for layout {
  for (a, b) in copper_pairs(within: 1mm) where a.net != b.net {
    if distance(a.shape, b.shape) < 2 * clearance_of(target, a, b) {
      finding(warning, "house.tight", at: [a.net, b.net], message: text("tight"))
    }
  }
}
check Twins for electrical {
  for (a, b) in pairs_of(TestPoint, TestPoint) where a.p == b.p {
    finding(info, "house.twins", at: b, message: "{a} and {b} probe one net")
  }
}

board Main() { //~ warning drc.unrouted
  net a
  let t = TestPoint() { p: a }
  let u = TestPoint() { p: a } //~ info house.twins
}
context Default {
  root: Main()
  target: JlcpcbStandard2L
}
