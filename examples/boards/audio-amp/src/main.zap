// A stereo amplifier for two 4 Ω speakers, fed from USB-C, with line inputs on a pin header.
use std::units::*
use std::electrical::*
use std::design::*
use std::passive::{Resistor, Capacitor}
use std::connector::{PinHeader, UsbCPin}
use std::package::*
use std::mech::MountingHole
use std::parts::{Usb4105, LtstC191kgkt, Blm18kg601}
use shop::parts::{Wj500v, Rvt1v101}
use ./pam8403::Pam8403

board Main() {
  net vbus is Supply { voltage: 5V ± 5% }
  net gnd is Return
  /// Line level, from outside: left and right.
    port line: [Net; 2]

  let j_usb = Usb4105() {
    pin[Vbus]: vbus, pin[Gnd]: gnd, pin[Shield]: gnd,
    _: nc,
  }
  let r_cc: [Resistor; 2] = Resistor(value: 5.1kΩ ± 1%, package: Chip(I0402)) { a: [j_usb.pin[Cc1], j_usb.pin[Cc2]], b: gnd }
  gen { for i in 0..2 { purpose(r_cc[i], PullDown(r_cc[i].a)) } }

  // Both control pins have a pull-up inside (ds, mute and shutdown operation); a wire to ground on the header mutes.
  let amp = Pam8403() { vdd: vbus, pvdd: vbus, gnd: gnd, pgnd: gnd, shdn: nc }
  let c_vdd = Capacitor(value: 1µF ± 10%, v_rated: >= 10V, dielectric: X7R, package: ChipCap(I0603)) { a: vbus, b: gnd }
  purpose(c_vdd, Decoupling(amp.vdd))
  let c_pvdd: [Capacitor; 2] = Capacitor(value: 1µF ± 10%, v_rated: >= 10V, dielectric: X7R, package: ChipCap(I0603)) {
    a: vbus, b: gnd,
  }
  purpose(c_pvdd, Decoupling(amp.pvdd))
  let c_bulk = Rvt1v101() { pos: vbus, neg: gnd }
  purpose(c_bulk, Bulk(vbus))
  let c_ref = Capacitor(value: 1µF ± 10%, v_rated: >= 10V, dielectric: X7R, package: ChipCap(I0603)) { a: amp.vref, b: gnd }

  // The input: a high-pass at 1 / (2 π 20 kΩ 470 nF) = 17 Hz, and a gain of 2 * 142 kΩ / 20 kΩ = 14 (23 dB).
  let r_in: [Resistor; 2] = Resistor(value: 20kΩ ± 1%, package: Chip(I0402)) { b: [amp.in_l, amp.in_r] }
  let c_in: [Capacitor; 2] = Capacitor(value: 470nF ± 10%, v_rated: >= 10V, dielectric: X7R, package: ChipCap(I0603)) {
    a: line, b: r_in.a,
  }
  assert r_in.all((r) => r.value >= amp.r_i_min)

  // Beads against interference where no LC filter follows (ds application note 2).
  let fb: [Blm18kg601; 4] = Blm18kg601() {
    a: [amp.left.p, amp.left.n, amp.right.p, amp.right.n],
  }
  let j_left = Wj500v() { pin: [fb[0].b, fb[1].b] }
  let j_right = Wj500v() { pin: [fb[2].b, fb[3].b] }

  let j_line = PinHeader(n: 5, i_rated: 1A) { pin: [line[0], gnd, line[1], gnd, amp.mute] }

  let led = LtstC191kgkt() { cathode: gnd }
  let r_led = Resistor(value: 1kΩ ± 1%, package: Chip(I0402)) { a: vbus, b: led.anode }
  let hole: [MountingHole; 4] = MountingHole()
}
