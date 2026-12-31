// --- case: ok
// The cabinet scale: a feeder with two breakers on a rail, a terminal strip, a 24 V supply and a motor in the field.
// Wires and cores are conductors with a cross-section; each is protected by the breaker or supply before it.
use std::units::*
use std::conductor::system_net
use std::electrical::*
use std::cabinet::*
use std::wiring::*

/// A power supply for the rail that limits its output to its rated current.
component Psu24(i_out: Current = 5A, width: Length = 40mm) {
  port l: Net is Supply
  port n: Net is Return
  port pe: Net is Earth
  port plus: Net is Supply { voltage: 24V ± 1%, protection: i_out }
  port minus: Net is Return
}
component Motor() {
  port l: Net is Supply { voltage: 230V ± 10% }
  port n: Net is Return
  port pe: Net is Earth
}
component Lamp() {
  port plus: Net is Supply { voltage: 24V ± 10% }
  port minus: Net is Return
}

cabinet Main() {
  // The feeder comes in with a 25 A fuse before it.
  port l: Net is Supply { voltage: 230V ± 10%, protection: 25A }
  port n: Net is Return
  port pe: Net is Earth

  // On the rail
  let q1 = Breaker(i_n: 16A, curve: C) { line: [w_l1.b] }
  let q2 = Breaker(i_n: 6A, curve: B) { line: [w_l2.b] }
  let psu = Psu24() { l: w_psu.b, n: n, pe: pe }
  let x1 = TerminalStrip(n: 4, i_rated: 24A)
  let x_pe = EarthTerminal() { inner: pe }
  let rail = DinRail(length: 200mm, gear: [q1.width, q2.width, psu.width, x1.width, x_pe.width])

  // In the ducts
  let w_l1 = Wire(section: 6mm2, length: 300mm, color: Brown) { a: l }
  let w_l2 = Wire(section: 6mm2, length: 320mm, color: Brown) { a: l }
  let w_motor = Wire(section: 2.5mm2, length: 400mm, color: Brown) { a: q1.load[0], b: x1.inner[0] }
  let w_n = Wire(section: 2.5mm2, length: 400mm, color: Blue) { a: n, b: x1.inner[1] }
  let w_psu = Wire(section: 1mm2, length: 250mm, color: Brown) { a: q2.load[0] }
  let w_plus = Wire(section: 0.75mm2, length: 350mm, color: Red) { a: psu.plus, b: x1.inner[2] }
  let w_minus = Wire(section: 0.75mm2, length: 350mm, color: Blue) { a: psu.minus, b: x1.inner[3] }

  // To the field
  let k1 = Cable(cores: 3, section: 2.5mm2, length: 12m, laid: C) {
    a: [x1.outer[0], x1.outer[1], x_pe.outer], b: [m1.l, m1.n, m1.pe],
  }
  let k2 = Cable(cores: 3, section: 0.75mm2, length: 4m .. 5m, laid: C) {
    a[0]: x1.outer[2], a[1]: x1.outer[3], a[2]: nc,
    b[0]: h1.plus, b[1]: h1.minus, b[2]: nc,
  }
  let m1 = Motor()
  let h1 = Lamp()

  assert (system_net(q1.load[0]) & nets of m1).len == 1
  assert m1.l.voltage in 200V .. 260V
  assert rail.free >= 50mm
}

// --- case: wire_too_thin
// 1.5 mm² in a duct carries 13.5 A, less than the breaker before it lets through.
use std::units::*
use std::electrical::*
use std::cabinet::*
use std::wiring::*

component Load() { port l: Net is Supply }
cabinet Main() {
  port l: Net is Supply
  let q = Breaker(i_n: 16A) { line: [l] }
  let thin = Wire(section: 1.5mm2, length: 1m) { a: q.load[0], b: x.inner[0] } //~ error assert.failed "more current than the wire carries"
  let x = TerminalStrip(n: 1, i_rated: 24A)
  // The rest of the run is protected by the same breaker.
  let k = Cable(cores: 1, section: 1.5mm2, length: 5m) { a: x.outer, b: [load.l] } //~ error assert.failed "than a core carries"
  let load = Load() //~ warning erc.no_return
  let good = Breaker(i_n: 10A) { line: [l] }
  let w = Wire(section: 1.5mm2, length: 1m) { a: good.load[0], b: other.l }
  let other = Load() //~ warning erc.no_return
}

// --- case: unprotected
// A supply without anything that limits its current; a signal needs nothing.
use std::units::*
use std::electrical::*
use std::passive::TestPoint
use std::wiring::*

component Load() { port l: Net is Supply }
cabinet Main() {
  port l: Net is Supply
  net s is Signal
  let w = Wire(section: 2.5mm2, length: 1m) { a: l, b: load.l } //~ error assert.failed "nothing limits the current"
  let load = Load() //~ warning erc.no_return
  let v = Wire(section: 0.5mm2, length: 1m) { a: s, b: tp.p }
  let tp = TestPoint()
}

// --- case: terminal_rating
use std::units::*
use std::electrical::*
use std::cabinet::*
use std::passive::TestPoint
use std::wiring::*

cabinet Main() {
  port l: Net
  let q = Breaker(i_n: 32A) { line: [l] }
  let w = Wire(section: 10mm2, length: 1m) { a: q.load[0], b: x.inner[0] }
  let x = TerminalStrip(n: 1, i_rated: 24A) { outer: [tp.p] } //~ error assert.failed "terminal is rated"
  let tp = TestPoint()
}

// --- case: earth_swapped
// The protective conductor of the cable ends at the supply terminal.
use std::units::*
use std::electrical::*
use std::wiring::*

component Motor() { port l: Net is Supply; port pe: Net is Earth }
cabinet Main() {
  port l: Net is Supply { protection: 10A }
  port pe: Net is Earth
  let k = Cable(cores: 2, section: 2.5mm2, length: 3m) { a: [l, pe], b: [m.pe, m.l] } //~ error meaning.exclusive "Earth"
  let m = Motor() //~ warning erc.no_return
}

// --- case: rail_full
use std::units::*
use std::cabinet::DinRail

cabinet Main() {
  let rail = DinRail(length: 100mm, gear: [70mm, 35mm]) //~ error assert.failed "wider than the rail"
}
