// --- case: relations
// `=` narrows both sides, `in` narrows the left side; `assert` only checks.
use std::units::*
use std::electrical::*

module Main() {
  net a { voltage: 3V .. 6V }
  net b { voltage: 5V .. 9V }
  net c
  a.voltage = b.voltage
  c.voltage in 1V .. 2V because "bias point"
  assert a.voltage in 5V .. 6V
  assert b.voltage in 5V .. 6V
  assert c.voltage in 1V .. 2V
}

// --- case: divider_relation
// A design that wants narrowing writes the relation: one resistor follows from the other and the ratio.
use std::units::*
use std::electrical::Net
use std::passive::Resistor

module Main() {
  port top: Net
  port mid: Net
  port bot: Net
  let hi = Resistor() { a: top, b: mid }
  let lo = Resistor(value: 10kΩ) { a: mid, b: bot }
  hi.value = lo.value * 3
  assert hi.value == 30kΩ
}

// --- case: empty
use std::units::*
use std::electrical::*
module Main() {
  net v { voltage: 5V ± 5% }
  v.voltage in <= 3.6V //~ error field.empty
}

// --- case: assert_states
use std::units::*
use std::electrical::*
module Main() {
  net v { voltage: 3V .. 5V }
  assert v.voltage <= 5V
  assert v.voltage >= 6V //~ error assert.failed
  assert v.voltage >= 4V //~ warning assert.undecided
}

// --- case: prefer
use std::units::*
use std::electrical::Net
use std::passive::Capacitor

module Main() {
  port a: Net
  port b: Net
  let c1 = Capacitor(value: >= 2.2µF prefer 4.7µF because "stability per datasheet") { a: a, b: b }
  let c2 = Capacitor(value: >= 1µF, v_rated: >= 10V prefer higher, esr: <= 1Ω prefer lower(asymptotic(10mΩ))) { a: a, b: b }
  let c3 = Capacitor(value: >= 2.2µF prefer 1µF) { a: a, b: b } //~ warning field.prefer_outside
}

// --- case: provide_and_require
// Provisions and requirements never narrow; the electrical rules compare them.
use std::units::*
use std::electrical::*

component Source() {
  port o: Net
  provide(o, voltage: 5V ± 5%, current: <= 1A)
}
component Sink() {
  port i: Net
  require(i, voltage: 4.5V .. 5.5V, because: "ds 6.3")
  require(i, voltage: <= 6V, level: abs_max)
  require(i, current: 200mA)
}
module Main() {
  net v { s.o }
  let s = Source()
  let k = Sink() { i: v }
  assert v.voltage <= 1kV //~ warning assert.undecided "nothing states `v.voltage`: `s.o` provides it"
}

// --- case: erc
use std::units::*
use std::electrical::*

component Source() {
  port o: Net
  provide(o, voltage: 5V ± 5%, current: <= 100mA)
}
component Weak() {
  port i: Net
  require(i, voltage: 3V .. 3.6V)
}
component Fragile() {
  port i: Net
  require(i, voltage: <= 4V, level: abs_max)
}
component Hungry() {
  port i: Net
  require(i, current: 200mA)
}
component Off() {
  port o: Net
  unavailable(o, because: "no output in this configuration")
}
module Main() {
  net v
  let s = Source() { o: v } //~ error erc.overload
  let a = Weak() { i: v } //~ error erc.range
  let b = Fragile() { i: v } //~ error erc.abs_max
  let c = Hungry() { i: v }
  let d = Off() { o: v } //~ error erc.unavailable
}

// --- case: unknown_field
use std::units::*
use std::electrical::*
component Sink() {
  port i: Net
  require(i, volts: 3V) //~ error elab.unknown_arg
  provide(i, volts: 3V) //~ error elab.unknown_arg
}

// --- case: cycle
// The cycle narrows towards 2 V in ever smaller steps; the cycle solver finds the end exactly.
use std::units::*
use std::electrical::*
module Main() {
  net a { voltage: 0V .. 100V }
  net b
  a.voltage = b.voltage / 2 + 1V
  b.voltage = a.voltage
  assert a.voltage == 2V
}

// --- case: cycle_empty
// Every round adds a volt: no value is left.
use std::units::*
use std::electrical::*
module Main() {
  net a { voltage: 0V .. 100V }
  net b
  a.voltage = b.voltage + 1V
  b.voltage = a.voltage //~ error field.empty
}

// --- case: unconverged
// The parabola touches the line at 2 V, so every step towards it is smaller than the one before: the bounds reached are
// kept and the cycle is named.
use std::units::*
use std::electrical::*
module Main() {
  net a { voltage: 0V .. 2V }
  net b
  a.voltage = b.voltage * b.voltage / 4V + 1V //~ info settle.unconverged
  b.voltage = a.voltage
  assert a.voltage >= 1.9V
}

// --- case: out
// An `out` is a must bound that users read and may narrow further.
use std::units::*
use std::electrical::Net

component Ldo() {
  port vout: Net
  vout.voltage = v_out
  out v_out: Voltage = 3.3V ± 2% because "ds table 1"
  out v_bias: Voltage
}
module Main() {
  net v
  let u = Ldo() { vout: v }
  u.v_bias = 1V
  assert v.voltage in 3.2V .. 3.4V
  assert u.v_bias == 1V
}

// --- case: out_conflict
use std::units::*
use std::electrical::Net

component Ldo() {
  port vout: Net
  vout.voltage = v_out
  out v_out: Voltage = 3.3V ± 2%
}
module Main() {
  net v { voltage: 5V } //~ error field.empty
  let u = Ldo() { vout: v }
}
