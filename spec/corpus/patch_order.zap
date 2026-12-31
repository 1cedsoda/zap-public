// --- case: default_default
// The fixed order of patches (spec 8.10, 8.11), one case for every pair of kinds: `default`, preset of a derived module,
// `override` (set and replace), `transform`. The asserts read the settled values.
//
// The outer scope wins, whatever the source order; what only the inner one sets stays.
use std::units::*
use std::electrical::Net
use std::passive::Resistor

module Inner() {
  port a: Net
  port b: Net
  let r = Resistor(value: 1kΩ) { a: a, b: b }
  default Resistor(v_rated: 10V, tolerance: 5%)
  assert r.v_rated == 50V
  assert r.tolerance == 5%
}
module Main() {
  port a: Net
  port b: Net
  let i = Inner() { a: a, b: b }
  default Resistor(v_rated: 50V)
}

// --- case: default_preset
// A preset is what a caller says: no `default` beats it.
use std::units::*
use std::electrical::Net
use std::passive::Resistor

component R1k = Resistor with { value: 1kΩ }
module Main() {
  port a: Net
  port b: Net
  default Resistor(value: 2kΩ, v_rated: 50V)
  let r = R1k() { a: a, b: b }
  assert r.value == 1kΩ
  assert r.v_rated == 50V
}

// --- case: default_override
// An inner `override` beats an outer `default`.
use std::units::*
use std::electrical::Net
use std::passive::Resistor

module Inner() {
  port a: Net
  port b: Net
  let r = Resistor(value: 1kΩ) { a: a, b: b }
  override r { v_rated: 25V }
  assert r.v_rated == 25V
  assert r.tolerance == 1%
}
module Main() {
  port a: Net
  port b: Net
  default Resistor(v_rated: 50V, tolerance: 1%)
  let i = Inner() { a: a, b: b }
}

// --- case: default_replace
// A module that an `override` puts in place takes the defaults for its own type.
use std::units::*
use std::electrical::Net
use std::passive::Resistor

component Shunt = Resistor with { tolerance: 1% }
module Inner() {
  port a: Net
  port b: Net
  let r = Resistor(value: 1kΩ) { a: a, b: b }
  assert r.value == 2kΩ
  assert r.v_rated == 50V
  assert r.tolerance == 1%
}
module Main() {
  port a: Net
  port b: Net
  default Shunt(v_rated: 50V)
  let i = Inner() { a: a, b: b }
  override i.r = Shunt(value: 2kΩ)
}

// --- case: default_transform
// A transform reads the patched value and has the last word; what it creates takes the defaults too.
use std::units::*
use std::electrical::Net
use std::passive::Resistor

fn load(ic: Instance) -> Fragment {
  let r = Resistor(value: 1MΩ) { a: ic.a, b: ic.b }
}
module Main() {
  port a: Net
  port b: Net
  transform Resistor where v_rated == 50V: (r) => { r; load(r) }
  transform Resistor where value == 1MΩ: (r) => r with { v_rated: 100V }
  default Resistor(v_rated: 50V)
  let r = Resistor(value: 1kΩ) { a: a, b: b }
  assert r.v_rated == 50V
}

// --- case: preset_preset
// The module derived last has the last word.
use std::units::*
use std::electrical::Net
use std::passive::Resistor

module Cell() {
  port a: Net
  port b: Net
  let r = Resistor(value: 1kΩ) { a: a, b: b }
  assert r.value == 3kΩ
  assert r.v_rated == 10V
}
module Two = Cell with { r.value: 2kΩ, r.v_rated: 10V }
module Three = Two with { r.value: 3kΩ }
module Main() {
  port a: Net
  port b: Net
  let i = Three() { a: a, b: b }
}

// --- case: preset_override
// Inside the derived module the entry replaces; an `override` of the user stands further out.
use std::units::*
use std::electrical::Net
use std::passive::Resistor

component R1k = Resistor with { value: 1kΩ }
module Cell() {
  port a: Net
  port b: Net
  let r = Resistor(value: 1kΩ) { a: a, b: b }
  override r { value: 5kΩ, v_rated: 5V }
  assert r.value == 3kΩ
  assert r.v_rated == 10V
}
module Two = Cell with { r.value: 2kΩ, r.v_rated: 10V }
module Main() {
  port a: Net
  port b: Net
  let i = Two() { a: a, b: b }
  let r = R1k() { a: a, b: b }
  override i.r { value: 3kΩ }
  override r { value: 4kΩ }
  assert r.value == 4kΩ
}

// --- case: preset_replace
// The outer replacement wins over that of the derived module; the settings of both apply to what stands there.
use std::units::*
use std::electrical::Net
use std::passive::Resistor

component Shunt = Resistor with { tolerance: 1% }
module Cell() {
  port a: Net
  port b: Net
  let r = Resistor(value: 1kΩ) { a: a, b: b }
  assert r.value == 3kΩ
  assert r.tolerance == 1%
  assert r.v_rated == 10V
}
module Two = Cell with { r = Resistor(value: 2kΩ), r.v_rated: 10V }
module Main() {
  port a: Net
  port b: Net
  let i = Two() { a: a, b: b }
  override i.r = Shunt(value: 3kΩ)
}

// --- case: preset_transform
use std::units::*
use std::electrical::Net
use std::passive::Resistor

component R1k = Resistor with { value: 1kΩ }
module Main() {
  port a: Net
  port b: Net
  transform R1k: (r) => r with { value: 2kΩ }
  let r = R1k() { a: a, b: b }
  assert r.value == 2kΩ
}

// --- case: override_override
// The outer scope wins per parameter; the inner one keeps the others.
use std::units::*
use std::electrical::Net
use std::passive::Resistor

module Inner() {
  port a: Net
  port b: Net
  let r = Resistor(value: 1kΩ) { a: a, b: b }
  override r { value: 2kΩ, v_rated: 10V }
  assert r.value == 3kΩ
  assert r.v_rated == 10V
}
module Main() {
  port a: Net
  port b: Net
  override i.r { value: 3kΩ }
  let i = Inner() { a: a, b: b }
}

// --- case: override_replace
// Settings apply to the module that stands there after all replacements, in whatever order they are written.
use std::units::*
use std::electrical::Net
use std::passive::Resistor

component Shunt = Resistor with { tolerance: 1% }
module Main() {
  port a: Net
  port b: Net
  let r = Resistor(value: 1kΩ) { a: a, b: b }
  override r { value: 3kΩ }
  override r = Shunt(value: 2kΩ)
  assert r.value == 3kΩ
  assert r.tolerance == 1%
}

// --- case: replace_replace
use std::units::*
use std::electrical::Net
use std::passive::Resistor

component Shunt = Resistor with { tolerance: 1% }
module Inner() {
  port a: Net
  port b: Net
  let r = Resistor(value: 1kΩ) { a: a, b: b }
  override r = Resistor(value: 2kΩ, tolerance: 5%)
  assert r.value == 3kΩ
  assert r.tolerance == 1%
}
module Main() {
  port a: Net
  port b: Net
  let i = Inner() { a: a, b: b }
  override i.r = Shunt(value: 3kΩ)
}

// --- case: override_transform
// A transform runs on the patched output, also that of an inner scope under an outer `override`.
use std::units::*
use std::electrical::Net
use std::passive::Resistor

module Inner() {
  port a: Net
  port b: Net
  let r = Resistor(value: 1kΩ) { a: a, b: b }
  transform Resistor where value == 3kΩ: (r) => r with { v_rated: 50V }
  assert r.value == 3kΩ
  assert r.v_rated == 50V
}
module Main() {
  port a: Net
  port b: Net
  let i = Inner() { a: a, b: b }
  override i.r { value: 3kΩ, v_rated: 10V }
}

// --- case: replace_transform
// A transform sees the module that an `override` put there, and may replace it again.
use std::units::*
use std::electrical::Net
use std::passive::Resistor

component Shunt = Resistor with { tolerance: 1% }
module Main() {
  port a: Net
  port b: Net
  let r = Resistor(value: 1kΩ) { a: a, b: b }
  transform Shunt: (r) => Resistor(value: 4kΩ, tolerance: 5%)
  override r = Shunt(value: 2kΩ)
  assert r.value == 4kΩ
  assert r.tolerance == 5%
}

// --- case: transform_transform
// The inner scope first, then the outer one.
use std::units::*
use std::electrical::Net
use std::passive::Resistor

module Inner() {
  port a: Net
  port b: Net
  let r = Resistor(value: 1kΩ) { a: a, b: b }
  transform Resistor where value == 1kΩ: (r) => r with { value: 2kΩ }
  assert r.value == 3kΩ
}
module Main() {
  port a: Net
  port b: Net
  transform Resistor where value == 2kΩ: (r) => r with { value: 3kΩ }
  let i = Inner() { a: a, b: b }
}

// --- case: created_by_lambda
use std::units::*
use std::electrical::Net
use std::passive::Resistor

module Main() {
  port a: Net
  port b: Net
  let r = Resistor(value: 1kΩ) { a: a, b: b }
  transform r: (r) => { r; let s = Resistor(value: 1MΩ) { a: r.a, b: r.b } }
  override r#lambda.s { value: 2MΩ, fitted: false }
}
// --- case: created
// What a transform created is patched at its derived path.
use std::units::*
use std::electrical::Net
use std::passive::Resistor

fn load(ic: Instance) -> Fragment {
  let r = Resistor(value: 1MΩ) { a: ic.a, b: ic.b }
}
module Main() {
  port a: Net
  port b: Net
  let r = Resistor(value: 1kΩ) { a: a, b: b }
  transform r: (r) => { r; load(r) }
  override r#load.r { value: 2MΩ }
  override r#load.q { value: 2MΩ } //~ error patch.no_target
}

// --- case: query_patched
// A query that decides structure counts what the patches made of the instances (9.7).
use std::units::*
use std::electrical::Net
use std::passive::{Resistor, TestPoint}

module Main() {
  port a: Net
  port b: Net
  let r = Resistor(value: 1kΩ) { a: a, b: b }
  when (Resistor where value > 5kΩ).len == 1 { let t = TestPoint() { p: a } }
  override r { value: 10kΩ }
  assert (TestPoint where true).len == 1
}

// --- case: query_opens_patch
// The condition was decided with `r` as it was before the patch; `t`, which it did not need, is patched.
use std::units::*
use std::electrical::Net
use std::passive::{Capacitor, Resistor}

module Main() {
  port a: Net
  port b: Net
  let r = Resistor(value: 1kΩ) { a: a, b: b }
  let t = Capacitor(value: 1uF) { a: a, b: b }
  when (Resistor where value < 5kΩ).len == 1 {
    let s = Resistor(value: 10kΩ) { a: a, b: b }
    override r { value: 10kΩ } //~ error elab.cycle
    override s { value: 20kΩ }
    default Capacitor(esr: 10mΩ)
    assert s.value == 20kΩ and t.esr == 10mΩ
  }
}

// --- case: query_transformed
// The finished module has another answer than the one that decided the condition.
use std::units::*
use std::electrical::Net
use std::passive::{Resistor, TestPoint}

module Main() {
  port a: Net
  port b: Net
  let r = Resistor(value: 1kΩ) { a: a, b: b }
  when (Resistor where true).len == 1 { let t = TestPoint() { p: a } } //~ error elab.cycle
  transform r: (r) => { r; let s = Resistor(value: 1MΩ) { a: r.a, b: r.b } }
}
