// Four contacts read over RS-485: a controller of 20 pins, a protected bus, 5 V from outside.
use std::units::*
use std::electrical::*
use std::design::*
use std::iface::Power
use std::passive::{Resistor, Capacitor}
use std::connector::PinHeader
use std::package::*
use std::mech::MountingHole
use std::parts::{Ap2112k33, LtstC191kgkt}
use shop::parts::Wj500v
use ./parts::{Stm32g030f6, Sn65hvd75, Psm712}

board Main() {
  net v5 is Supply { voltage: 5V ± 10% }
  net v3 is Supply
  net gnd is Return
  net bus_a
  net bus_b

  let j_power = Wj500v() { pin: [v5, gnd] }
  let ldo = Ap2112k33() { vin: v5, vout: v3, gnd: gnd, en: v5 }
  let c_in = Capacitor(value: 1µF ± 10%, v_rated: >= 16V, dielectric: X7R, package: ChipCap(I0603)) { a: v5, b: gnd }
  let c_out = Capacitor(value: 1µF ± 10%, v_rated: >= 16V, dielectric: X7R, package: ChipCap(I0603)) { a: v3, b: gnd }
  let rail = Power { vcc: v3, gnd: gnd }

  let mcu = Stm32g030f6() { pwr: rail, _: nc }
  let c_mcu = Capacitor(value: 100nF ± 10%, v_rated: >= 16V, dielectric: X7R, package: ChipCap(I0402)) { a: v3, b: gnd }
  purpose(c_mcu, Decoupling(mcu.pwr.vcc))
  let c_bulk = Capacitor(value: 4.7µF ± 10%, v_rated: >= 10V, dielectric: X5R, package: ChipCap(I0603)) { a: v3, b: gnd }
  purpose(c_bulk, Bulk(mcu.pwr.vcc))
  let c_reset = Capacitor(value: 100nF ± 10%, v_rated: >= 16V, dielectric: X7R, package: ChipCap(I0402)) { a: mcu.nrst, b: gnd }

  // Receives always but while it sends: both enables on one pin, low until the controller drives it.
  let phy = Sn65hvd75() { pwr: rail, d: mcu.pa2, r: mcu.pa3, de: mcu.pa1, re_n: mcu.pa1, a: bus_a, b: bus_b }
  let c_phy = Capacitor(value: 100nF ± 10%, v_rated: >= 16V, dielectric: X7R, package: ChipCap(I0402)) { a: v3, b: gnd }
  purpose(c_phy, Decoupling(phy.pwr.vcc))
  let r_de = Resistor(value: 10kΩ ± 1%, package: Chip(I0402)) { a: mcu.pa1, b: gnd }
  purpose(r_de, PullDown(mcu.pa1))
  let tvs = Psm712() { line: [bus_a, bus_b], gnd: gnd }
  let j_bus = Wj500v() { pin: [bus_a, bus_b] }
  // For the last node of the bus: closed with a jumper.
  let r_term = Resistor(value: 120Ω ± 1%, package: Chip(I1206)) { a: bus_a }
  let j_term = PinHeader(n: 2, i_rated: 1A) { pin: [r_term.b, bus_b] }

  // Each contact pulls its input to ground: 10 kΩ up, 1 kΩ and 100 nF against bounce and touch.
  net contact: [Net; 4]
  let j_in = PinHeader(n: 5, i_rated: 1A) { pin: [gnd, contact[0], contact[1], contact[2], contact[3]] }
  let r_up: [Resistor; 4] = Resistor(value: 10kΩ ± 1%, package: Chip(I0402)) { a: v3, b: contact }
  let r_in: [Resistor; 4] = Resistor(value: 1kΩ ± 1%, package: Chip(I0402)) {
    a: contact, b: [mcu.pa4, mcu.pa5, mcu.pa6, mcu.pa7],
  }
  let c_debounce: [Capacitor; 4] = Capacitor(value: 100nF ± 10%, v_rated: >= 16V, dielectric: X7R, package: ChipCap(I0402)) {
    a: r_in.b, b: gnd,
  }

  let led = LtstC191kgkt() { cathode: gnd }
  let r_led = Resistor(value: 1kΩ ± 1%, package: Chip(I0402)) { a: mcu.pb0, b: led.anode }
  let j_debug = PinHeader(n: 4, i_rated: 1A) { pin: [v3, mcu.pa14, gnd, mcu.pa13] }
  let hole: [MountingHole; 4] = MountingHole()

  assert tvs.v_rwm in phy.v_bus
}
