// A USB to serial adapter at 3.3 V that resets an ESP32 and puts it into its loader, as the boards of Espressif do.
use std::units::*
use std::electrical::*
use std::design::*
use std::passive::{Resistor, Capacitor}
use std::connector::{PinHeader, UsbCPin}
use std::package::*
use std::parts::{Ap2112k33, Usblc62sc6, Usb4105, LtstC191kgkt}
use shop::parts::LtstC191krkt
use ./parts::{Ch340c, Mmbt3904}

board Main() {
  net vbus is Supply { voltage: 5V ± 5% }
  net v3 is Supply
  net gnd is Return
  net dp
  net dm
  net tx
  net rx

  let j_usb = Usb4105() {
    pin[Vbus]: vbus, pin[Gnd]: gnd, pin[Shield]: gnd, pin[Dp1]: dp, pin[Dp2]: dp, pin[Dn1]: dm, pin[Dn2]: dm,
    _: nc,
  }
  let r_cc: [Resistor; 2] = Resistor(value: 5.1kΩ ± 1%, package: Chip(I0402)) { a: [j_usb.pin[Cc1], j_usb.pin[Cc2]], b: gnd }
  gen { for i in 0..2 { purpose(r_cc[i], PullDown(r_cc[i].a)) } }
  let esd = Usblc62sc6() { io1: dp, io2: dm, vbus: vbus, gnd: gnd }

  let ldo = Ap2112k33() { vin: vbus, vout: v3, gnd: gnd, en: vbus }
  let c_in = Capacitor(value: 1µF ± 10%, v_rated: >= 16V, dielectric: X7R, package: ChipCap(I0603)) { a: vbus, b: gnd }
  let c_out = Capacitor(value: 10µF ± 10%, v_rated: >= 10V, dielectric: X5R, package: ChipCap(I0805)) { a: v3, b: gnd }

  let u = Ch340c() { vcc: v3, v3: v3, gnd: gnd, dp: dp, dm: dm, txd: tx, rxd: rx, _: nc }
  let c_u = Capacitor(value: 100nF ± 10%, v_rated: >= 16V, dielectric: X7R, package: ChipCap(I0402)) { a: v3, b: gnd }
  purpose(c_u, Decoupling(u.vcc))

  // Each transistor pulls its line down only while the two signals differ, so opening the port resets nothing.
  let q_en = Mmbt3904() { emitter: u.rts_n }
  let r_en = Resistor(value: 10kΩ ± 1%, package: Chip(I0402)) { a: u.dtr_n, b: q_en.base }
  let q_boot = Mmbt3904() { emitter: u.dtr_n }
  let r_boot = Resistor(value: 10kΩ ± 1%, package: Chip(I0402)) { a: u.rts_n, b: q_boot.base }

  let j_out = PinHeader(n: 6, i_rated: 1A) { pin: [gnd, v3, tx, rx, q_en.collector, q_boot.collector] }

  // Both lines rest high: a light is on while a zero is on its line.
  let led_tx = LtstC191kgkt() { cathode: tx }
  let r_tx = Resistor(value: 1kΩ ± 1%, package: Chip(I0402)) { a: v3, b: led_tx.anode }
  let led_rx = LtstC191krkt() { cathode: rx }
  let r_rx = Resistor(value: 1kΩ ± 1%, package: Chip(I0402)) { a: v3, b: led_rx.anode }
}
