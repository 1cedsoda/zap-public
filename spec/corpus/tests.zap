// --- case: ok
// A test over a design; a list for a parameter is a sweep. `zap check` type-checks it, `zap test` runs it.
use std::units::*
use std::electrical::*
use std::test::*

component Reg() {
  port vin: Net
  port vout: Net
}
module Main() {
  net v5
  net v3
  let u = Reg() { vin: v5, vout: v3 }
}
test Startup(rise: Time = [10µs, 100µs]) for Main {
  plan(samples: 100, seed: 7)
  let r = transient(stop: 2ms, step: 1µs, supply: [ramp(v5, from: 0V, to: 5V, in: rise)])
  assert r.v(v3).settled(within: 1%, by: 1ms)
  assert worst_case(r.v(v3).max) <= 3.465V
}
test Rest for Main {
  let r = operating_point(supply: [ramp(v5, from: 5V, to: 5V, in: 0s)])
  assert r.v(v3).min >= 3V
}

// --- case: every_form
// What a test can ask of a run, and what it can state itself.
use std::units::*
use std::electrical::*
use std::passive::{Resistor, Capacitor}
use std::model::{draws, stores, induces, rectifies}
use std::test::*

/// A filter in one part, with a clamp.
component Clamped() {
  port a: Net
  port b: Net
  port gnd: Net
  induces(a, b, inductance: 1µH ± 20%, series: 0.1Ω .. 0.2Ω)
  stores(b, gnd, capacitance: 1nF ± 10%, series: <= 0.1Ω)
  rectifies(gnd, b, forward: 0.7V .. 0.9V, at: 10mA, breakdown: 5V ± 5%)
}

module Main() {
  net vin is Supply
  net out
  net gnd is Return
  let r = Resistor(value: 1kΩ ± 1%) { a: vin, b: out }
  let c = Capacitor(value: 100nF ± 10%) { a: out, b: gnd }
  net clamped
  let f = Clamped() { a: out, b: clamped, gnd: gnd }
}
test Course(to: Voltage = [1V, 2V], load: Current = 10µA) for Main {
  draws(out, gnd, load)
  let r = transient(stop: 1ms, step: 1µs, supply: [ramp(vin, from: 0V, to: to, in: 10µs, after: 50µs)])
  assert r.v(out).reaches(0.9V .. 2.1V, by: 800µs) because "the next stage starts then"
  assert worst_case(r.v(out).level(at: 800µs)) >= 0.9V
}
test Response for Main {
  let r = ac(vin, from: 10Hz, to: 100kHz, supply: [ramp(vin, from: 0V, to: 1V, in: 1ms)])
  assert r.gain(out, frequency: 1592Hz) <= 0.8
  assert r.phase(out, frequency: 1592Hz) <= 0deg
}

// --- case: no_run
use std::units::*
use std::electrical::Net
use std::test::*
module Main() { net v }
test T for Main {
  assert v.level(at: 1ms) <= 3V //~ error type.mismatch
}
// --- case: unknown_net
use std::units::*
use std::electrical::Net
use std::test::*
module Main() { net v }
test T for Main {
  let r = operating_point(supply: [])
  assert r.v(w).max <= 3V //~ error name.unresolved
}

// --- case: models
// Where a model comes from: what a datasheet gives as typical alone, a contact, and the file of the maker.
use std::units::*
use std::electrical::*
use std::passive::{Resistor, Capacitor}
use std::model::{draws, contacts, simulates}
use std::test::*

component Sensor() {
  port vcc: Net
  port gnd: Net
  draws(vcc, gnd, Range { nominal: 10µA })
}
component Plug() {
  port pin: [Net; 2]
  contacts(pin)
}
component Amplifier() {
  port a: Net
  port y: Net
  port gnd: Net
  simulates("models/amplifier.lib", name: "AMP1", pins: {"IN": a, "OUT": y, "VEE": gnd},
    origin: "https://example.com/amp1", licence: "free to use, not to pass on")
}

module Main() {
  net vin is Supply
  net out
  net y
  net gnd is Return
  let j = Plug() { pin: [vin, gnd] }
  let r = Resistor(value: 1kΩ ± 1%) { a: vin, b: out }
  let u = Sensor() { vcc: out, gnd: gnd }
  let amp = Amplifier() { a: out, y: y, gnd: gnd }
}
test Rest for Main {
  let r = transient(stop: 1ms, step: 1µs, supply: [ramp(vin, from: 0V, to: 3V, in: 10µs)])
  assert r.v(y).max <= 3V
}
