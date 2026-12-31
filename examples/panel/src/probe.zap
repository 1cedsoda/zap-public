/// A temperature probe on a wire: the sensor of the node on a board of its own, for a place the node does not fit.
use std::units::*
use std::electrical::*
use std::iface::{Power, I2C}
use std::i18n::text
use std::package::*
use std::passive::Capacitor
use std::connector::PinHeader
use std::parts::Tmp1075

board Probe() title text("Probe", zh: "探头") {
  // Interface
  port rail: Power { voltage: 3.3V ± 5% }
  port bus: I2C

  // Nets
  net v3 { rail.vcc }
  net gnd is Return { rail.gnd }

  // Content
  let j = PinHeader(n: 4, i_rated: 1A) { pin: [gnd, v3, bus.sda, bus.scl] }
  // Its address is one above that of the sensor on the node.
  let sensor = Tmp1075() { pwr: rail, i2c: bus, a0: v3, a1: gnd, a2: gnd, alert: nc }
  let c = Capacitor(value: 100nF ± 10%, dielectric: X7R, package: ChipCap(I0402)) { a: v3, b: gnd }
}
