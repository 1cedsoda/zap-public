// Humidity and temperature over Wi-Fi, supplied and programmed over USB-C.
use std::units::*
use std::electrical::*
use std::design::*
use std::iface::Power
use std::passive::{Resistor, Capacitor}
use std::connector::UsbCPin
use std::package::*
use std::mech::MountingHole
use std::parts::{Ap2112k33, Usblc62sc6, Usb4105, LtstC191kgkt}
use shop::parts::Ts1187
use ./parts::{Esp32c3Wroom02, Sht40}

board Main() {
  net vbus is Supply { voltage: 5V ± 5% }
  net v3 is Supply
  net gnd is Return
  net dp
  net dn
  net sda
  net scl
  net en

  let j_usb = Usb4105() {
    pin[Vbus]: vbus, pin[Gnd]: gnd, pin[Shield]: gnd, pin[Dp1]: dp, pin[Dp2]: dp, pin[Dn1]: dn, pin[Dn2]: dn,
    _: nc,
  }
  let r_cc: [Resistor; 2] = Resistor(value: 5.1kΩ ± 1%, package: Chip(I0402)) { a: [j_usb.pin[Cc1], j_usb.pin[Cc2]], b: gnd }
  gen { for i in 0..2 { purpose(r_cc[i], PullDown(r_cc[i].a)) } }
  let esd = Usblc62sc6() { io1: dp, io2: dn, vbus: vbus, gnd: gnd }

  let ldo = Ap2112k33() { vin: vbus, vout: v3, gnd: gnd, en: vbus }
  let c_in = Capacitor(value: 1µF ± 10%, v_rated: >= 16V, dielectric: X7R, package: ChipCap(I0603)) { a: vbus, b: gnd }
  let c_out = Capacitor(value: 10µF ± 10%, v_rated: >= 10V, dielectric: X5R, package: ChipCap(I0805)) { a: v3, b: gnd }

  let mcu = Esp32c3Wroom02() {
    pwr: Power { vcc: v3, gnd: gnd }, en: en, usb_p: dp, usb_n: dn, io4: sda, io5: scl,
    _: nc,
  }
  let c_mcu = Capacitor(value: 100nF ± 10%, v_rated: >= 16V, dielectric: X7R, package: ChipCap(I0402)) { a: v3, b: gnd }
  purpose(c_mcu, Decoupling(mcu.pwr.vcc))
  let c_burst = Capacitor(value: 10µF ± 10%, v_rated: >= 10V, dielectric: X5R, package: ChipCap(I0805)) { a: v3, b: gnd }
  purpose(c_burst, Bulk(mcu.pwr.vcc))

  // The module starts 10 ms after its supply, or when the button is let go.
  let r_en = Resistor(value: 10kΩ ± 1%, package: Chip(I0402)) { a: v3, b: en }
  let c_en = Capacitor(value: 1µF ± 10%, v_rated: >= 6.3V, dielectric: X5R, package: ChipCap(I0402)) { a: en, b: gnd }
  let s_reset = Ts1187() { a: en, b: gnd }
  // Held during a reset, the button starts the loader; for that the other two strapping pins are high.
  let r_strap: [Resistor; 2] = Resistor(value: 10kΩ ± 1%, package: Chip(I0402)) { a: v3, b: [mcu.io8, mcu.io2] }
  let s_boot = Ts1187() { a: mcu.io9, b: gnd }

  let sensor = Sht40() { sda: sda, scl: scl, vdd: v3, vss: gnd }
  let c_sensor = Capacitor(value: 100nF ± 10%, v_rated: >= 16V, dielectric: X7R, package: ChipCap(I0402)) { a: v3, b: gnd }
  purpose(c_sensor, Decoupling(sensor.vdd))
  let r_i2c: [Resistor; 2] = Resistor(value: 4.7kΩ ± 1%, package: Chip(I0402)) { a: v3, b: [sda, scl] }
  purpose(r_i2c[0], PullUp(sda))
  purpose(r_i2c[1], PullUp(scl))

  let led = LtstC191kgkt() { cathode: gnd }
  let r_led = Resistor(value: 1kΩ ± 1%, package: Chip(I0402)) { a: mcu.io10, b: led.anode }
  let hole: [MountingHole; 2] = MountingHole()

  assert ldo.i_out_max >= mcu.i_supply + 10mA
}
