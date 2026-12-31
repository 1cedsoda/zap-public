use std::units::*
use std::electrical::*
use std::design::*
use std::iface::{Power, I2C}
use std::passive::{Resistor, Capacitor}
use std::connector::{UsbCPin, PinHeader}
use std::package::*
use std::parts::{Ap2112k33, Tmp1075, Usb4105, LtstC191kgkt}

/// A temperature sensor on I2C, fed from USB-C, on a four-pin header.
board Main() {
  net vbus is Supply
  net v3 is Supply
  net gnd is Return

  let usb = Power { vcc: vbus, gnd: gnd, voltage: 5V ± 5% }
  let rail = Power { vcc: v3, gnd: gnd }
  let bus = I2C { speed: 100kHz }
  let I2C { sda, scl, .. } = bus

  let j_usb = Usb4105() {
    pin[Vbus]: vbus, pin[Gnd]: gnd, pin[Shield]: gnd,
    pin[Cc1]: r_cc1.a, pin[Cc2]: r_cc2.a,
    _: nc,
  }
  let r_cc1 = Resistor(value: 5.1kΩ ± 1%, package: Chip(I0402)) { b: gnd }
  purpose(r_cc1, PullDown(r_cc1.a))
  let r_cc2 = Resistor(value: 5.1kΩ ± 1%, package: Chip(I0402)) { b: gnd }
  purpose(r_cc2, PullDown(r_cc2.a))

  let ldo = Ap2112k33() { vin: vbus, vout: v3, gnd: gnd, en: vbus }
  let c_in = Capacitor(value: 1µF ± 10%, v_rated: >= 10V, dielectric: X7R, package: ChipCap(I0805)) { a: vbus, b: gnd }
  let c_out = Capacitor(value: 1µF ± 10%, v_rated: >= 10V, dielectric: X7R, package: ChipCap(I0805)) { a: v3, b: gnd }

  // Address 0x48: A0 to A2 low.
  let sensor = Tmp1075() { pwr: rail, i2c: bus, a0: gnd, a1: gnd, a2: gnd, alert: nc }
  let c_sensor = Capacitor(value: 100nF ± 10%, v_rated: >= 10V, dielectric: X7R, package: ChipCap(I0402)) { a: v3, b: gnd }
  purpose(c_sensor, Decoupling(sensor.pwr.vcc))
  let r_sda = Resistor(value: 4.7kΩ ± 5%, package: Chip(I0402)) { a: v3, b: sda }
  purpose(r_sda, PullUp(sda))
  let r_scl = Resistor(value: 4.7kΩ ± 5%, package: Chip(I0402)) { a: v3, b: scl }
  purpose(r_scl, PullUp(scl))

  let led = LtstC191kgkt() { cathode: gnd }
  let r_led = Resistor(value: 1kΩ ± 1%, package: Chip(I0402)) { a: v3, b: led.anode }

  let j_out = PinHeader(n: 4, i_rated: 1A) { pin: [gnd, v3, sda, scl] }

  rail.current_max = ldo.i_out_max
}
