// --- case: sugar
// Every sugar form and its plain form.
use std::units::*

module Main() {
  assert same(10kΩ ± 1%, Range { min: 9.9kΩ, max: 10.1kΩ, nominal: 10kΩ })
  assert same(10kΩ +5% -10%, Range { min: 9kΩ, max: 10.5kΩ, nominal: 10kΩ })
  assert same(5V +0.2V -0.1V, Range { min: 4.9V, max: 5.2V, nominal: 5V })
  assert same(4.5V .. 5.5V, Range { min: 4.5V, max: 5.5V })
  assert same(>= 100nF, Range { min: 100nF })
  assert same(<= 3A, Range { max: 3A })
  assert 5V in 3.3V | 5V
  assert not (4V in 3.3V | 5V)
  assert (10kΩ ± 1%).nominal == 10kΩ
  assert same((10kΩ +5% -10%).tol, -10% .. 5%)
}

// --- case: bound_precedence
// A prefix bound takes the whole sum: `>= 2 * x` is `>= (2 * x)`, and is at least every value of its operand.
use std::units::*

module Main() {
  let x = 4V .. 5V
  assert same(>= 2 * x, Range { min: 10V })
  assert same(<= x, Range { max: 4V })
  assert -2 ^ 2 == -4
}

// --- case: exact
// Values from literals are rationals.
use std::units::*

module Main() {
  let third = 1V / 3
  assert third * 3 == 1V
  assert 5V ± 5% in <= 5.25V
  assert 0.1mm + 0.2mm == 0.3mm
}

// --- case: invalid
use std::units::*
let bad = 5V .. 4V //~ error range.invalid
let end = (1V .. 2V) .. 4V //~ error range.invalid
let one_sided = 5V ± 1A //~ error units.mismatch

// --- case: no_nominal
use std::units::*
let n = (1V .. 2V).nominal //~ error range.no_nominal

// --- case: three_valued
// `not`, `and` and `or` over undecided tests: the open value makes the first assert undecided.
use std::units::*
use std::electrical::*
use std::passive::Resistor

module Main() {
  port a: Net
  port b: Net
  let r = Resistor(value: 1kΩ .. 2kΩ) { a: a, b: b }
  assert r.value <= 1.5kΩ //~ warning assert.undecided "`r.value` of `Resistor` is 1kΩ .. 2kΩ"
  assert r.value <= 1.5kΩ or r.value >= 1kΩ
}

// --- case: typical
// A value that a datasheet only calls typical is every value: no test holds with it, its nominal can still be read.
use std::units::*

component Reg() {
  out v_drop: Voltage = Range { nominal: 320mV } because "ds page 3, typical"
  out i_max: Current = 600mA
}
module Main() {
  let u = Reg()
  assert u.v_drop <= 1V //~ warning assert.undecided "`u.v_drop` of `Reg` is only typical (320mV)"
  assert 5V >= 3.3V + u.v_drop //~ warning assert.undecided "`u.v_drop` of `Reg` is only typical (320mV)"
  assert u.v_drop.nominal == 320mV
  assert (3.3V + u.v_drop).nominal == 3.62V
  assert u.i_max >= 500mA
}
