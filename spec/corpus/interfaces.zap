// --- case: ok
// Pack, unpack, arguments in the type, a nested interface, a relation between fields, an optional member.
use std::units::*
use std::electrical::*
use std::iface::{SPI, Swd}

interface Rail {
  net vcc is Supply
  net gnd is Return
  field voltage: Voltage
  voltage = vcc.voltage
}
interface Link {
  rail: Rail
  net data: [Net; 2]
}
component Dev() {
  port link: Link
  port spi: SPI(n_cs: 2)
  port swd: Swd { nreset: Some }
}
module Main() {
  port v: Net { voltage: 5V ± 5% }
  port g: Net
  net rst
  let rail = Rail { vcc: v, gnd: g }
  let link = Link { rail: rail }
  let Link { data, .. } = link
  let spi = SPI(n_cs: 2) {}
  let swd = Swd { nreset: rst }
  let u = Dev() { link: link, spi: spi, swd: swd }
  let w = Dev() { link: link, spi: spi, swd: swd }
  connect data[0], data[1]
  assert rail.voltage in 4.7V .. 5.3V
}

// --- case: unpack
use std::electrical::Net
use std::iface::I2C

module Main() {
  let bus = I2C {}
  let I2C { sda } = bus //~ error type.missing_field
  let I2C { sdl, .. } = bus //~ error type.unknown_member
}

// --- case: unpack_unnamed
// The nets of a bundle that is written out have its name, so it needs one before it is taken apart.
use std::electrical::Net
use std::iface::I2C
use std::passive::TestPoint

module Main() {
  net a
  let I2C { sda, .. } = I2C { sda: a } //~ error elab.anonymous_instance
  let t = TestPoint() { p: a }
}
// --- case: in_place
// An interface without a name of its own joins the fields of the port it is given to.
use std::units::*
use std::electrical::*
use std::iface::Power

component Dev() { port pwr: Power { voltage: 3V .. 3.6V } }
module Main() {
  net v is Supply { voltage: 3.3V }
  net g is Return
  let u = Dev() { pwr: Power { vcc: v, gnd: g } }
  assert u.pwr.voltage == 3.3V
}

// --- case: conflict
// Connecting unifies the fields of both sides.
use std::units::*
use std::electrical::Net

interface Wire { net d; field speed: Frequency }
component Slow() { port bus: Wire { speed: <= 100kHz } }
component Fast() { port bus: Wire { speed: >= 400kHz } } //~ error field.empty
module Main() {
  let bus = Wire {}
  let s = Slow() { bus: bus }
  let f = Fast() { bus: bus }
}

// --- case: interface_argument
use std::electrical::Net
use std::iface::SPI
component Dev() { port spi: SPI(cs: 2) } //~ error elab.unknown_arg

// --- case: across_and_through
// A connection kind says what is equal (`across`), what adds up (`through`) and what is only a property.
use std::units::*

connection Pipe: fluid {
  across pressure: Pressure
  through flow: Velocity
  field diameter: Length
}
module Main() {
  net a: Pipe { pressure: 3Pa }
  net b: Pipe
  connect a, b
  assert b.pressure == 3Pa
}

// --- case: circle
// Two interfaces that contain each other have no members to make.
use std::electrical::Net

interface Inner { net x; other: Outer } //~ error elab.cycle
interface Outer { net y; inner: Inner }
module Main() {
  port p: Outer
}
