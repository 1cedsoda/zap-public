// --- case: led
// A chain is the `connect` statements one would write. The way through the LED is declared in its header.
use std::units::*
use std::electrical::*
use std::passive::{Resistor, Led}

board Main() {
  port vin: Net
  port gnd: Net
  let r = Resistor(value: 1kΩ)
  let led = Led(color: Red)
  connect vin -> r -> led -> gnd
}

// --- case: led_written
// The same circuit without a chain: the same netlist as `led`.
use std::units::*
use std::electrical::*
use std::passive::{Resistor, Led}

board Main() {
  port vin: Net
  port gnd: Net
  let r = Resistor(value: 1kΩ)
  let led = Led(color: Red)
  connect vin, r.a
  connect r.b, led.anode
  connect led.cathode, gnd
}

// --- case: net_in_the_middle
// A net or a pin in the middle is on both sides of itself; a line may end with the arrow.
use std::units::*
use std::electrical::*
use std::passive::{Resistor, Capacitor, TestPoint}

board Main() {
  port vin: Net
  port gnd: Net
  net mid
  let r1 = Resistor(value: 1kΩ)
  let r2 = Resistor(value: 1kΩ)
  let c = Capacitor(value: 1µF)
  let t = TestPoint()
  connect vin -> r1 -> mid -> r2 ->
    t.p -> c -> gnd
}

// --- case: pair
// A pair takes a part against its way, and gives a way through a part that declares none.
use std::units::*
use std::electrical::*
use std::passive::{Resistor, Zener}

component Mosfet() {
  port gate: Net
  port source: Net
  port drain: Net
}
board Main() {
  port vin: Net
  port drive: Net
  net vz
  net gnd
  let r = Resistor(value: 1kΩ)
  let z = Zener(v_z: 5.1V)
  let q = Mosfet() { gate: drive }
  connect vin -> r -> vz -> (z.cathode, z.anode) -> (q.drain, q.source) -> gnd
}

// --- case: no_way
// A part with more ports is an error that names them; so is one whose two ports have names that no header orders.
use std::units::*
use std::electrical::*
use std::passive::{Resistor, TestPoint}

component Mosfet() {
  port gate: Net
  port source: Net
  port drain: Net
}
component Can() {
  port neg: Net
  port pos: Net
}
component Block() {
  port a: [Net; 2]
  port b: [Net; 2]
}
module Main() {
  net x
  net y
  let q = Mosfet()
  let c = Can()
  let t = TestPoint()
  let b = Block()
  connect x -> q -> y //~ error connect.no_way "gate, source, drain"
  connect x -> c -> y //~ error connect.no_way "neg and pos"
  connect x -> t -> y //~ error connect.no_way "one port, p"
  connect x -> b -> y //~ error connect.no_way "nothing says"
}

// --- case: ends
// A chain ends at connection points.
use std::units::*
use std::electrical::*
use std::passive::{Resistor, Led}

module Main() {
  net x
  net y
  let r = Resistor(value: 1kΩ)
  let led = Led(color: Red)
  let s = Resistor(value: 1kΩ)
  connect x -> r -> led //~ error connect.chain_end "`led` is a part"
  connect (s.a, s.b) -> y //~ error connect.chain_end
}

// --- case: header
// `through` names two ports of the module; a derived module keeps the way of its base.
use std::units::*
use std::electrical::*
use std::passive::{Resistor, Led}

component Fuse() through line -> load {
  port load: Net
  port line: Net
}
component RedLed = Led with { color: Red }
component Odd() through a -> c { //~ error name.unresolved
  port a: Net
  port b: Net
}
component Loop() through a -> a { //~ error type.mismatch
  port a: Net
  port b: Net
}
board Main() {
  port vin: Net
  port gnd: Net
  let f = Fuse()
  let r = Resistor(value: 1kΩ)
  let led = RedLed()
  connect vin -> f -> r -> led -> gnd
}

// --- case: inherited
use std::units::*
use std::electrical::*
use std::passive::{Resistor, Led}

component Fuse() through line -> load {
  port load: Net
  port line: Net
}
component RedLed = Led with { color: Red }
board Main() {
  port vin: Net
  port gnd: Net
  let f = Fuse()
  let r = Resistor(value: 1kΩ)
  let led = RedLed()
  connect vin -> f -> r -> led -> gnd
}

// --- case: collections
// Each arrow broadcasts: four strands, and one resistor before all of two LEDs.
use std::units::*
use std::electrical::*
use std::passive::{Resistor, Led}

enum Side { Left, Right }

board Main() {
  port data: [Net; 4]
  port vcc: Net
  port gnd: Net
  let r: [Resistor; 4] = Resistor(value: 1kΩ)
  let led: [Led; 4] = Led(color: Red)
  connect data -> r -> led -> gnd
  let r_all = Resistor(value: 100Ω)
  let lamp: {Side: Led} = Led(color: Green)
  connect vcc -> r_all -> lamp -> gnd
}

// --- case: collection_keys
use std::units::*
use std::electrical::*
use std::passive::{Resistor, Led}

module Main() {
  net vcc
  net gnd
  let r: [Resistor; 2] = Resistor(value: 1kΩ)
  let led: [Led; 3] = Led(color: Red)
  connect vcc -> r -> led -> gnd //~ error type.broadcast_keys
}

// --- case: interfaces
// A module with interface ports is a link too: whole `Power` values are joined.
use std::units::*
use std::electrical::*
use std::iface::Power
use std::passive::{Ferrite, TestPoint}

module Bead() through input -> output {
  port input: Power
  port output: Power
  let fb = Ferrite()
  connect input.vcc -> fb -> output.vcc
  connect input.gnd, output.gnd
}
board Main() {
  port supply: Power
  let first = Bead()
  let second = Bead()
  let clean = Power {}
  let t = TestPoint() { p: clean.vcc }
  let g = TestPoint() { p: clean.gnd }
  connect supply -> first -> second -> clean
  connect supply.gnd, clean.gnd
}

// --- case: kinds
// What leaves one link has to fit what enters the next.
use std::units::*
use std::electrical::*
use std::iface::I2C
use std::passive::Resistor

module Main() {
  net x
  let bus = I2C {}
  let r = Resistor(value: 1kΩ)
  connect x -> r -> bus //~ error connect.kind_mismatch
  let s = Resistor(value: 1kΩ) { a: x, b: x }
  connect x -> 5V -> x //~ error connect.kind_mismatch
}

// --- case: not_both
// A statement is a list or a chain.
use std::electrical::Net
use std::passive::Resistor

module Main() {
  net x
  net y
  let r = Resistor() { a: x, b: y }
  connect x, y -> r -> x //~ error syntax.unexpected_token
}

// --- case: arrow_at_line_start
use std::electrical::Net
use std::passive::Resistor

module Main() {
  net x
  net y
  let r = Resistor()
  connect x -> r //~ error connect.chain_end
    -> y //~ error syntax.expected_expression
}

// --- case: module_argument
// Which module stands behind a parameter, its use says.
use std::units::*
use std::electrical::*
use std::passive::{Resistor, TestPoint}

module Between(part: module) {
  port x: Net
  port y: Net
  let p = part()
  connect x -> p -> y //~ error connect.no_way "one port, p"
}
board Main() {
  port x: Net
  port y: Net
  net z
  let good = Between(part: Resistor(value: 1kΩ)) { x: x, y: z }
  let bad = Between(part: TestPoint) { x: z, y: y }
}

// --- case: through_is_a_name
// `through` is a word of the header only.
use std::electrical::Net
use std::passive::TestPoint

module Main() {
  port through: Net
  let t = TestPoint() { p: through }
}
