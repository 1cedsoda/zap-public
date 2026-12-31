// --- case: ok
// `fn`, `gen`, `for` over a range and a collection, `if`, shadowing `let`, indexed instances, lambdas as values.
use std::units::*
use std::electrical::Net
use std::passive::{Led, LedColor, Resistor}

fn scaled(xs: [Resistance], f: (Resistance) -> Resistance) -> [Resistance] { xs.map(f) }
fn limited(v: Resistance) -> Resistance {
  let v = 2 * v
  if v > 5kΩ then 5kΩ else v
}

module Main() {
  port drive: [Net; 3]
  gen {
    for a in 0..3, b in 0..3 where a != b {
      let led[a, b] = Led(color: Red) { anode: drive[a], cathode: drive[b] }
    }
    let values = scaled([1kΩ, 3kΩ], (v) => limited(v))
    for v in values {
      if v == 5kΩ { let r_big = Resistor(value: v) { a: drive[0], b: drive[1] } }
      else { let r_small = Resistor(value: v) { a: drive[1], b: drive[2] } }
    }
  }
}

// --- case: called_again
// A lambda made after a call of the function it is given to leaves the names of that function as they are.
use std::units::*
use std::electrical::Net

fn summed(xs: [Int], f: (Int) -> Int) -> Int {
  let above = xs.filter((x) => x > 1)
  let first = f(xs[0])
  first + f(above[0]) + xs.len
}
module Main() {
  net a
  let one = summed([1, 2], (x) => x)
  let other = summed([10, 20, 30], (x) => 2 * x)
  assert one == 5
  assert other == 43
}

// --- case: recursion
use std::units::*
fn f(n: Int) -> Int { g(n) } //~ error eval.recursion
fn g(n: Int) -> Int { f(n - 1) }

// --- case: recursion_through_value
// Calls through a function value count for the call graph too.
fn apply(f: (Int) -> Int, n: Int) -> Int { f(n) }
fn loop_(n: Int) -> Int { apply(loop_, n) } //~ error eval.recursion

// --- case: budget
use std::electrical::Net
module Main() {
  net a
  gen { for i in 0..100000, j in 0..100000 { let x = i * j } } //~ error eval.budget
}

// --- case: duplicate_path
use std::electrical::Net
use std::passive::TestPoint
module Main() {
  net a
  gen { for i in 0..2 { let t = TestPoint() { p: a } } } //~ error gen.duplicate_path
}

// --- case: result
use std::units::*
fn f(n: Int) -> Voltage { n } //~ error type.mismatch
fn g(n: Int) -> Int {
  n + 1 //~ error stmt.no_effect
  n
}

// --- case: loop_in_design
// `for` belongs to code mode.
use std::electrical::Net
module Main() {
  net a
  for i in 0..2 { net b } //~ error stmt.code_only
}
