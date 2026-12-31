// A CAN node whose bus side has its own supply and ground. The logic side takes 3.3 V or 5 V from the header, the bus side 5 V
// from the bus cable. The bus pins take -27 V to 40 V; nothing more protects them.
use std::units::*
use std::electrical::*
use std::design::*
use std::passive::{Resistor, Capacitor}
use std::connector::PinHeader
use std::package::*
use std::mech::MountingHole
use std::parts::LtstC191kgkt
use shop::parts::Wj500v
use std::insulation::insulation
use ./iso1050::Iso1050Dub

board Main() {
  port txd: Net
  port rxd: Net
  net v_logic is Supply { voltage: 3V .. 5.5V }
  net gnd is Return
  net v_bus is Supply { voltage: 5V ± 5% }
  net gnd_bus is Return
  net canh
  net canl

  let j_logic = PinHeader(n: 4, i_rated: 1A) { pin: [v_logic, txd, rxd, gnd] }
  let u = Iso1050Dub() { vcc1: v_logic, gnd1: gnd, txd: txd, rxd: rxd, vcc2: v_bus, gnd2: gnd_bus, canh: canh, canl: canl }
  let c_logic = Capacitor(value: 100nF ± 10%, v_rated: >= 16V, dielectric: X7R, package: ChipCap(I0402)) { a: v_logic, b: gnd }
  purpose(c_logic, Decoupling(u.vcc1))
  let c_side = Capacitor(value: 100nF ± 10%, v_rated: >= 16V, dielectric: X7R, package: ChipCap(I0402)) { a: v_bus, b: gnd_bus }
  purpose(c_side, Decoupling(u.vcc2))
  let c_bulk = Capacitor(value: 10µF ± 10%, v_rated: >= 10V, dielectric: X5R, package: ChipCap(I0805)) { a: v_bus, b: gnd_bus }
  purpose(c_bulk, Bulk(v_bus))

  let j_bus = Wj500v() { pin: [canh, canl] }
  let j_power = Wj500v() { pin: [v_bus, gnd_bus] }

  // 120 Ω in two halves, for a node at the end of the bus: closed with a jumper.
  let j_term = PinHeader(n: 2, i_rated: 1A) { pin: [canh, r_h.a] }
  let r_h = Resistor(value: 60.4Ω ± 1%, package: Chip(I0805)) { b: r_l.a }
  let r_l = Resistor(value: 60.4Ω ± 1%, package: Chip(I0805)) { b: canl }
  let c_mid = Capacitor(value: 4.7nF ± 10%, v_rated: >= 50V, dielectric: X7R, package: ChipCap(I0603)) { a: r_h.b, b: gnd_bus }

  // The two sides are apart so that no current flows between their grounds. That protects nobody.
  insulation([v_logic, gnd, txd, rxd], class: functional, working: 60V)

  let led = LtstC191kgkt() { cathode: gnd_bus }
  let r_led = Resistor(value: 2.2kΩ ± 1%, package: Chip(I0402)) { a: v_bus, b: led.anode }
  let hole: [MountingHole; 4] = MountingHole()
}
