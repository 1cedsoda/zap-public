//! A microcontroller with two sensors on a bus, fed by a regulator, with a plug for the bus.
use std::units::*
use std::electrical::*
use std::design::*
use std::iface::{Power, I2C}
use std::passive::{Resistor, Capacitor}
use std::connector::PinHeader
use std::parts::{Ap2112k33, Tmp1075, LtstC191kgkt}

component Mcu() {
  port pwr: Power
  port avdd: Net
  port vreg_out: Net
  port dvdd: Net
  port scl: Net
  port sda: Net
  port irq_in: Net
  port reset_in: Net
  port led_out: Net
}

board Main() {
  net v5 is Supply
  net v3 is Supply
  net gnd is Return
  // The chip makes it for itself, and nothing says that it is a supply.
  net vcore
  let rail = Power { vcc: v3, gnd: gnd }
  let bus = I2C { speed: 100kHz }
  let I2C { sda, scl, .. } = bus

  let j_in = PinHeader(n: 2, i_rated: 1A) { pin: [gnd, v5] }
  let reg = Ap2112k33() { vin: v5, vout: v3, gnd: gnd, en: v5 }
  let c1 = Capacitor(value: 1µF) { a: v5, b: gnd }
  let c2 = Capacitor(value: 1µF) { a: v3, b: gnd }
  let mcu = Mcu() { pwr: rail, avdd: v3, scl: scl, sda: sda, vreg_out: vcore, dvdd: vcore }
  let c3 = Capacitor(value: 100nF) { a: v3, b: gnd }
  let c4 = Capacitor(value: 100nF) { a: v3, b: gnd }
  let c5 = Capacitor(value: 1µF) { a: v3, b: gnd }
  let c8 = Capacitor(value: 1µF) { a: vcore, b: gnd }
  let r_reset = Resistor(value: 10kΩ) { a: v3, b: mcu.reset_in }
  let r_led = Resistor(value: 1kΩ) { a: mcu.led_out, b: led.anode }
  let led = LtstC191kgkt() { cathode: gnd }
  let warm = Tmp1075() { pwr: rail, i2c: bus, a0: gnd, a1: gnd, a2: gnd, alert: mcu.irq_in }
  let c6 = Capacitor(value: 100nF) { a: v3, b: gnd }
  let cold = Tmp1075() { pwr: rail, i2c: bus, a0: v3, a1: gnd, a2: gnd, alert: nc }
  let c7 = Capacitor(value: 100nF) { a: v3, b: gnd }
  let r_sda = Resistor(value: 4.7kΩ) { a: v3, b: sda }
  purpose(r_sda, PullUp(sda))
  let r_scl = Resistor(value: 4.7kΩ) { a: v3, b: scl }
  purpose(r_scl, PullUp(scl))
  let j_bus = PinHeader(n: 4, i_rated: 1A) { pin: [gnd, v3, sda, scl] }
}
