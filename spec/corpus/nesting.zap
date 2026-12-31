// --- case: without_end
// A module that contains itself has no end.
use std::electrical::*

module Loop() { //~ error elab.cycle
  port a: Net
  let inner = Loop() { a: a }
}
module Main() {
  net a
  let loop = Loop() { a: a }
}

// --- case: over_another
// The circle may lead over another module; the first of them in the source has the finding.
use std::electrical::*

module Outer() { //~ error elab.cycle
  port a: Net
  let inner = Inner() { a: a }
}
module Inner() {
  port a: Net
  let outer = Outer() { a: a }
}
module Main() {
  net a
  let o = Outer() { a: a }
}

// --- case: under_a_condition
// A condition that some depth does not meet changes nothing: a chain is a collection, not a module in itself.
use std::electrical::*
use std::passive::TestPoint

module Chain(n: Int) { //~ error elab.cycle
  port a: Net
  let t = TestPoint() { p: a }
  when n > 1 { let rest = Chain(n: n - 1) { a: a } }
}
module Main() {
  net a
  let c = Chain(n: 3) { a: a }
}
