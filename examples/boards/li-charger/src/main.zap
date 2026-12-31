// Charges one Li-ion cell from USB-C at 500 mA and cuts it off when it is too full, too empty or shorted. The load takes
// its current from the terminal; the return of the load and of the charger is `gnd`, that of the cell is `cell_n`.
use std::units::*
use std::electrical::*
use std::design::*
use std::passive::{Resistor, Capacitor}
use std::connector::UsbCPin
use std::package::*
use std::mech::MountingHole
use std::parts::{Usb4105, LtstC191kgkt}
use std::insulation::insulation
use shop::parts::{Wj500v, S2bPhSm4, LtstC191krkt}
use ./parts::{Tp4056, Dw01a, Fs8205a}

board Main() {
  net vbus is Supply { voltage: 5V ± 5% }
  net bat is Supply
  net gnd is Return
  net cell_n is Return

  let j_usb = Usb4105() {
    pin[Vbus]: vbus, pin[Gnd]: gnd, pin[Shield]: gnd,
    _: nc,
  }
  let r_cc: [Resistor; 2] = Resistor(value: 5.1kΩ ± 1%, package: Chip(I0402)) { a: [j_usb.pin[Cc1], j_usb.pin[Cc2]], b: gnd }
  gen { for i in 0..2 { purpose(r_cc[i], PullDown(r_cc[i].a)) } }

  // The charger, as the second typical application of its datasheet.
  let charger = Tp4056() { vcc: vbus, gnd: gnd, bat: bat, ce: vbus, temp: gnd }
  let r_prog = Resistor(value: 2.2kΩ ± 1%, package: Chip(I0402)) { a: charger.prog, b: gnd }
  let c_in = Capacitor(value: 10µF ± 10%, v_rated: >= 10V, dielectric: X5R, package: ChipCap(I0805)) { a: vbus, b: gnd }
  purpose(c_in, Decoupling(charger.vcc))
  let c_bat = Capacitor(value: 10µF ± 10%, v_rated: >= 10V, dielectric: X5R, package: ChipCap(I0805)) { a: bat, b: gnd }
  purpose(c_bat, Decoupling(charger.bat))

  // Red while it charges, green when it is done.
  let led_charge = LtstC191krkt() { anode: vbus }
  let r_charge = Resistor(value: 1kΩ ± 1%, package: Chip(I0402)) { a: led_charge.cathode, b: charger.chrg }
  let led_done = LtstC191kgkt() { anode: vbus }
  let r_done = Resistor(value: 1kΩ ± 1%, package: Chip(I0402)) { a: led_done.cathode, b: charger.stdby }

  // The protection, as the typical application of the DW01A.
  let guard = Dw01a() { gnd: cell_n, td: nc }
  let r_vcc = Resistor(value: 100Ω ± 5%, package: Chip(I0402)) { a: bat, b: guard.vcc }
  let c_vcc = Capacitor(value: 100nF ± 10%, v_rated: >= 10V, dielectric: X7R, package: ChipCap(I0402)) { a: guard.vcc, b: cell_n }
  purpose(c_vcc, Decoupling(guard.vcc))
  let r_vm = Resistor(value: 1kΩ ± 1%, package: Chip(I0402)) { a: guard.vm, b: gnd }
  let switch = Fs8205a() { s1: cell_n, g1: guard.od, s2: gnd, g2: guard.oc, d: nc }

  // While the switch is open, the return of the cell is up to 4.3 V below or 5.25 V above the other one.
  insulation([cell_n], class: functional, working: 9.6V)

  let j_cell = S2bPhSm4() { pin: [bat, cell_n] }
  let j_load = Wj500v() { pin: [bat, gnd] }
  let hole: [MountingHole; 2] = MountingHole()

  /// What the cell is charged with.
  out i_charge: Current = charger.k_charge / r_prog.value
  /// The load at which the protection opens.
  out i_trip: Current = guard.v_over / (2 * switch.r_on.max)
  assert i_charge <= j_cell.i_rated
}
