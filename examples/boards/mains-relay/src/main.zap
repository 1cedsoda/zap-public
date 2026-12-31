// A relay for one mains load, switched by a logic signal of 3.3 V or 5 V, with its own 5 V supply. The coil and the mains are
// kept apart by a slot in the board. The relay has no reinforced insulation, so the logic side must not be touched
// either: this is a board for inside a case.
use std::units::*
use std::electrical::*
use std::passive::Resistor
use std::connector::PinHeader
use std::package::*
use std::mech::MountingHole
use std::parts::LtstC191kgkt
use std::package::terminal::ScrewTerminalPackage
use shop::parts::{Wj500v, Rvt1v101}
use std::insulation::*
use ./parts::{HlkPm01, Srd05, Fuse392, Varistor10d561, Ao3400a, D1n4148w}

/// The largest load.
let i_load = 5A

board Main() {
  // Peak values of 265 V AC.
  net line { voltage: -375V .. 375V }
  net neutral { voltage: 0V }
  net fused
  net switched
  net v5 is Supply
  net gnd is Return
  port ctl: Net

  // With lands of 2.5 mm two poles have the 2.5 mm between line and neutral that `mains` asks for.
  let j_mains = Wj500v(package: Custom(ScrewTerminalPackage(n: 2, land: 2.5mm))) { pin: [line, neutral] }
  let j_load = Wj500v(package: Custom(ScrewTerminalPackage(n: 2, land: 2.5mm))) { pin: [switched, neutral] }

  let fuse = Fuse392() { a: line, b: fused }
  let surge = Varistor10d561() { a: fused, b: neutral }
  let supply = HlkPm01() { l: fused, n: neutral, vout: v5, gnd: gnd }
  let c_bulk = Rvt1v101() { pos: v5, neg: gnd }

  let relay = Srd05() { coil_a: v5, com: line, no: switched, nc_contact: nc }
  let q = Ao3400a() { drain: relay.coil_b, source: gnd }
  let d = D1n4148w() { anode: relay.coil_b, cathode: v5 }
  let r_gate = Resistor(value: 100Ω ± 5%, package: Chip(I0603)) { a: ctl, b: q.gate }
  let r_off = Resistor(value: 10kΩ ± 5%, package: Chip(I0603)) { a: q.gate, b: gnd }

  // The signals of the 5 V side, with the drop of the diode that takes the current of the coil. No distance of the board
  // follows from one that is not known.
  ctl.voltage = 0V .. 5.5V
  q.gate.voltage = 0V .. 5.5V
  relay.coil_b.voltage = 0V .. 7V
  led.anode.voltage = 0V .. 7V

  // Lit while the relay is on.
  let led = LtstC191kgkt() { cathode: relay.coil_b }
  let r_led = Resistor(value: 1kΩ ± 1%, package: Chip(I0603)) { a: v5, b: led.anode }

  let j_logic = PinHeader(n: 3, i_rated: 1A) { pin: [v5, ctl, gnd] }
  let hole: [MountingHole; 4] = MountingHole()

  // The contact without a net has the voltage of the line while the relay is off.
  let live = mains([line, neutral, fused, switched, relay.nc_contact], nominal: 230V, category: cat_ii)
  // The copper keeps the distances of reinforced insulation, so the board is not the weakest place. The relay is: its maker
  // tests coil against contact with 1500 V AC only, which is no reinforced insulation.
  insulation([line, neutral, fused, switched, relay.nc_contact], class: reinforced)

  assert i_load <= j_load.i_rated
  /// What the transistor and the diode carry.
  out i_coil: Current = v5.voltage / relay.r_coil
  assert i_coil <= d.i_f
}
