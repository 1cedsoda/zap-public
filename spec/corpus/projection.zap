// --- case: members
// A member of a collection of interface values (`u.ch.in_p`, the `in_p` of every channel) is a collection and connects
// element by element.
use std::electrical::*

interface Channel {
  net in_p
  net in_n
  net out
}
component Amp(n: Int = 2) {
  port ch: [Channel; n]
}
module Main() {
  port sig_in: [Net; 2]
  port sig_out: [Net; 2]
  let u = Amp(n: 2)
  connect u.ch.in_p, sig_in
  connect u.ch.out, sig_out
  connect u.ch.in_n, sig_out
}

// --- case: other_length
use std::electrical::*

interface Channel {
  net in_p
  net out
}
component Amp(n: Int = 2) {
  port ch: [Channel; n]
}
module Main() {
  port sig_in: [Net; 3]
  port sig_out: [Net; 2]
  let u = Amp(n: 2)
  connect u.ch.in_p, sig_in //~ error type.broadcast_keys
  connect u.ch.out, sig_out
}

// --- case: keys_in_any_order
// Keys are a set: the order they are written in says nothing.
use std::units::*
use std::electrical::*
use std::passive::Resistor

module Channel(value: Resistance) {
  port drive: Net
  port back: Net
  let r = Resistor(value: value) { a: drive, b: back }
}
module Main() {
  port gnd: Net
  port drive: {["status", "power", "error"]: Net}
  let chan: {["power", "status", "error"]: Channel} = Channel(value: 1kΩ) { drive: drive, back: gnd }
}

// --- case: other_keys
use std::electrical::*
use std::passive::TestPoint

module Main() {
  port drive: {["a", "b"]: Net}
  let t: {["a", "b", "c"]: TestPoint} = TestPoint()
  connect t.p, drive //~ error type.broadcast_keys
}

// --- case: stated_once
// An interface relates its field to that of a member once; every value of it carries the relation at its own place.
use std::units::*
use std::electrical::*

interface Rail {
  net vcc is Supply
  net gnd is Return
  field voltage: Voltage
  voltage = vcc.voltage
}
interface Both {
  main: Rail
  aux: Rail
}
component Load() {
  port rail: Rail
  assert rail.vcc.voltage in 3.2V .. 3.4V
}
module Main() {
  net input: Rail
  net both: Both
  input.voltage = 3.3V ± 1%
  both.aux.vcc.voltage = 5V
  let u1 = Load() { rail: input }
  assert both.aux.voltage == 5V
  assert input.vcc.voltage in 3.2V .. 3.4V
}
