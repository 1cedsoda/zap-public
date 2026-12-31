// --- case: ok
// Declaration, implication, members, pairs, an exclusive family, a derived meaning, `is` with a sum.
use std::units::*
use std::electrical::{Net, require}

meaning Loud
meaning Quiet
exclusive [Loud, Quiet]
meaning Audio: Quiet { self.frequency in 20Hz .. 20kHz }
meaning Mic {
  out: Audio
  bias: Quiet { require(self, voltage: 1.8V .. 3V) }
}
meaning Slow = nets where frequency <= 1kHz
meaning Link { tx: Loud, rx: Loud, pairs tx <-> rx }

module Main() {
  net m is Mic.out + Marked
  net b is Mic.bias { voltage: 2V ± 1% }
  assert m.frequency in 0Hz .. 20kHz
}
meaning Marked

// --- case: exclusive
use std::electrical::*
module Main() {
  net v is Supply
  net g is Return //~ error meaning.exclusive
  connect v, g
}

// --- case: unknown
use std::electrical::*
module Main() {
  net v is Suply //~ error meaning.unknown
  net c is I2C.clk //~ error meaning.unknown
}

// --- case: pairing
use std::electrical::*
component Uart() { port tx: Net is UART.tx }
module Main() {
  net t
  let a = Uart() { tx: t }
  let b = Uart() { tx: t } //~ warning meaning.pairing
}

// --- case: conflict
// An implication is a must bound: the net cannot hold both.
use std::units::*
use std::electrical::*
module Main() {
  net s is I2C.scl { rise_time: 2µs } //~ error field.empty
}

// --- case: derived_form
use std::electrical::*
meaning Odd = nets where foo(self) //~ error name.unresolved

// --- case: assign
// Pin offers (`can`), an assignment (a solver result that counts as a connection) and a fixed pin.
use std::electrical::*
use std::iface::I2C

component Mcu() {
  port p0: Net can [I2C(0).sda, Gpio]
  port p1: Net can [I2C(0).scl, Gpio]
  port p2: Net can [I2C(1).sda]
  port p3: Net can [I2C(1).scl]
}
component Sensor() { port i2c: I2C }
module Main() {
  let mcu = Mcu() { _: nc }
  let bus = assign(mcu, I2C) //~ warning erc.obligation
  let s = Sensor() { i2c: bus }
  pin(bus.sda, mcu.p2)
}

// --- case: assign_impossible
use std::electrical::*
use std::iface::I2C

component Mcu() {
  port p0: Net can [I2C(0).sda]
  port p1: Net can [I2C(1).scl]
}
module Main() {
  let mcu = Mcu() { _: nc }
  let bus = assign(mcu, I2C) //~ error assign.unsatisfiable
}

// --- case: pin_not_offered
use std::electrical::*
use std::iface::I2C

component Mcu() {
  port p0: Net can [I2C(0).sda]
  port p1: Net can [I2C(0).scl]
}
module Main() {
  let mcu = Mcu() { _: nc }
  let bus = assign(mcu, I2C)
  pin(bus.sda, mcu.p1) //~ error assign.not_offered
}

// --- case: swappable
// Which pins and gates can take each other's place. A collection stands for its elements; one alone swaps with nobody.
use std::electrical::*
use std::active::OpampChannel

component Amplifier(n: Int = 2) {
  port ch: [OpampChannel; n]
  port v_pos: Net
  port v_neg: Net
  swappable(ch)
}
component Plug() {
  port pin: [Net; 4]
  port shield: Net
  swappable([pin[0], pin[1]])
}
module Main() {
  let amp = Amplifier() { _: nc }
  let single = Amplifier(n: 1) { _: nc }
  let a = Plug() { _: nc }
  let b = Plug() { _: nc }
  swappable([a.pin[2], a.shield])
  swappable([a.pin[0], b.pin[0]]) //~ error type.mismatch
  swappable([amp.ch[0], amp.v_pos]) //~ error type.mismatch
}
