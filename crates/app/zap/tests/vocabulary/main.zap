use std::units::*
use std::conductor::conducts
use std::design::{ allow, designate, limits, market, maturity, note, provenance, purpose, todo, waive }
use std::electrical::*
use std::iface::I2C
use std::insulation::{ insulation, mains }
use std::layout::ImpedanceProfile
use std::mech::{ MountingHole, mated, mating_face }
use std::model::{ blocks, contacts, draws, holds, induces, rectifies, regulates, resists, simulates, stores }
use std::package::*
use std::passive::{ Capacitor, Resistor, TestPoint }
use std::si::*
use std::symbol::*
use std::test::*

package Land() -> [layout, body] {
  pad("1", shape: rect(1mm, 1mm), at: (-1mm, 0mm))
  pad("2", shape: circle(d: 1.2mm), at: (1mm, 0mm), rot: 90deg, layers: through, drill: 0.6mm)
  marking(silk(near), shape: outline(rect(4mm, 2mm), width: 0.15mm))
  line(silk(near), shape: segment((-2mm, 0mm), (2mm, 0mm)))
  footprint("Land")
}

symbol Drawing() -> [schematic] {
  stroke(boundary(rect(5.08mm, 5.08mm)), width: 0.2mm)
  pin_anchor("a", at: (-5.08mm, 0mm), edge: left)
}

component Reg() {
  port vin: Net
  port vout: Net
  port gnd: Net
  port nr: Net

  provide(vout, voltage: 2.5V ± 1%)
  require(vin, voltage: 0V .. 6V, because: "absolute maximum")
  unavailable(nr, because: "only a filter hangs on it")
  regulates(vin, vout, gnd, voltage: 2.5V ± 1%, quiescent: 1mA, dropout: 200mV, limit: 10mA)
  blocks(nr, gnd)
}

component Load() {
  port a: Net
  port b: Net

  resists(a, b, 1kΩ ± 10%)
  draws(a, b, 1mA .. 2mA)
  swappable([a, b])
}

component Tank() {
  port a: Net
  port b: Net
  port c: Net

  stores(a, b, capacitance: 1µF ± 10%, series: 10mΩ .. 20mΩ)
  induces(b, c, inductance: 1µH ± 20%, series: 0.1Ω .. 0.2Ω)
  rectifies(a, c, forward: 0.6V .. 0.8V, at: 10mA)
}

component Cell() {
  port p: Net
  port n: Net

  holds(p, n, 5V ± 5%)
}

component Socket() {
  port a: Net
  port b: Net

  mating_face(at: (0mm, 0mm, 6mm), rot: 90deg)
  contacts(a)
  simulates("socket.lib", name: "SOCKET", pins: {"A": a, "B": b}, origin: "the maker's page", licence: "MIT")
}

component Mcu() {
  port p0: Net can [I2C(0).sda]
  port p1: Net can [I2C(0).scl]
  port p2: Net can [I2C(1).sda]
  port p3: Net can [I2C(1).scl]
}

component Sensor() {
  port i2c: I2C
}

module Pair() {
  port a: Net
  port b: Net

  let r1 = Resistor(value: 1kΩ) { a: a, b: b }
  let r2 = Resistor(value: 1kΩ) { a: a, b: b }
}

module Main() {
  // Interface
  port a: Net
  port b: Net
  port vcc: Net is Supply
  port gnd: Net is Return
  port shield: Net

  // Content
  let r = Resistor(value: 1kΩ .. 2kΩ) { a: a, b: b }
  note(r, "check the value after the first prototype")
  designate(r, "R7")
  allow(r, Frozen)
  plane_cover(r, of: gnd, on: top)
  let c = Capacitor(value: 100nF) { a: b, b: gnd }
  purpose(c, Bulk(b))
  let t: [TestPoint; 4] = TestPoint() { p: a }
  let u: [TestPoint; 2] = TestPoint() { p: b }
  let p = Pair() { a: a, b: b }
  let hole = MountingHole()
  let mcu = Mcu() { _: nc }
  let bus = assign(mcu, I2C)
  let sensor = Sensor() { i2c: bus }
  let r_sda = Resistor(value: 4.7kΩ) { a: vcc, b: bus.sda }
  purpose(r_sda, PullUp(bus.sda))
  let r_scl = Resistor(value: 4.7kΩ) { a: vcc, b: bus.scl }
  purpose(r_scl, PullUp(bus.scl))

  // Rules
  assert r.value <= 1.5kΩ

  provenance(
    source: "kicad", id: "Device:R", url: "https://example.org/R", licence: "CC-BY-SA-4.0", fetched: 2026-12-28, hash: "sha256:00",
    status: verified { by: "charlie", on: 2026-12-28 }, at: r,
  )
  maturity(draft, at: r)
  market(nrnd, at: r, because: "ds page 1")
  limits(datasheet("ds page 2"), at: r)
  pin(bus.sda, mcu.p2)
  conducts(gnd, shield)
  mated(plug: [a], socket: [b])
  waive("assert.undecided", because: "selection decides the value", by: "charlie", until: 2099-12-31)
  todo(a, "measure the inrush current", who: "charlie", due: 2099-01-15)
  xsignal("sense", from: a, to: b)
  passes(shield, gnd)
  match_length([bus.sda, bus.scl], within: 1mm)
  match_delay([bus.sda, bus.scl], within: 20ps)
  max_length(bus.sda, 100mm)
  max_delay(bus.scl, 2ns)
  max_parallel(a, victim: b, length: 10mm)
  return_path(bus.scl, within: 3mm)
  supply_vias(vcc, count: 2)
  plane_neck(gnd, min: 2mm)
  mains([a], nominal: 230V, category: cat_ii)
  insulation([a], class: reinforced, others: [gnd])
  max_drop(vcc, max: 50mV)
}

test Startup for Main {
  plan(samples: 100, seed: 7)
}
