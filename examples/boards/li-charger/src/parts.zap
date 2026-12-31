/// The charger, the protection and its switch as this board uses them, each from the datasheet LCSC serves.

use std::units::*
use std::electrical::*
use std::package::{Package, PadId}
use std::parts::PartId
use std::symbol::Symbol

/// Nanjing Top Power TP4056: a linear charger for one Li-ion cell, 4.2 V, up to 1 A, in ESOP-8. Datasheet REV 2.4.
component Tp4056(
  part: PartId = PartId {
    manufacturer: "TOPPOWER(Nanjing Extension Microelectronics)",
    mpn: "TP4056-42-ESOP8",
    datasheet: "https://www.lcsc.com/datasheet/lcsc_datasheet_1809261820_TOPPOWER-Nanjing-Extension-Microelectronics-TP4056-42-ESOP8_C16581.pdf",
    source: Datasheet,
  },
  /// The metal under the part is 3.3 x 2.4 mm (ds package description).
  package: Package = SoicEp8 { ep_width: 2.4mm, ep_length: 3.3mm },
  symbol: Symbol = Box { left: [[vcc, ce], [chrg, stdby]], right: [[bat], [temp, prog]], bottom: [[gnd]] },
  pads: {Pin: PadId} = {temp: 1, prog: 2, gnd: [3, 9], vcc: 4, bat: 5, stdby: 6, chrg: 7, ce: 8},
) {
  port vcc: Net is Supply
  port gnd: Net is Return
  port bat: Net
  port prog: Net
  /// To ground: no thermistor.
  port temp: Net
  port ce: Net
  /// Both sink the current of an LED.
  port chrg: Net
  port stdby: Net

  require(vcc, voltage: -0.3V .. 8V, level: abs_max, because: "ds absolute maximum ratings, input supply voltage")
  require(vcc, voltage: 4V .. 8V, because: "ds electrical characteristics, input supply voltage")
  provide(bat, voltage: 4.2V ± 1%, current: <= 1A, because: "ds electrical characteristics, VFLOAT")

  /// The charge current is this over the resistor at `prog`: 1100 at 1 V, 425 mA to 575 mA with 2.2 kΩ.
  out k_charge: Voltage = Range { min: 935V, max: 1265V, nominal: 1100V } because "ds electrical characteristics, IBAT with 2.2 kΩ"
}

/// PUOLOP DW01A: watches one cell and opens the switch in its return: 4.3 V, 2.5 V, 150 mV across the switch. Rev B.
component Dw01a(
  part: PartId = PartId {
    manufacturer: "PUOLOP",
    mpn: "DW01A",
    datasheet: "https://www.lcsc.com/datasheet/lcsc_datasheet_1912111437_PUOLOP-DW01A_C351410.pdf",
    source: Datasheet,
  },
  package: Package = Sot23(6),
  symbol: Symbol = Box { left: [[vcc], [gnd]], bottom: [[od, oc]], right: [[vm, td]] },
  pads: {Pin: PadId} = {od: 1, vm: 2, oc: 3, td: 4, vcc: 5, gnd: 6},
) {
  port vcc: Net
  port gnd: Net is Return
  port od: Net
  port oc: Net
  port vm: Net
  /// A test pin, left open.
  port td: Net

  require(vcc, voltage: 0V .. 10V, level: abs_max, because: "ds absolute maximum ratings, VDD to VSS")

  /// The voltage across both transistors that counts as too much current.
  out v_over: Voltage = 130mV .. 170mV because "ds electrical characteristics, overcurrent protection voltage"
}

/// FUXINSEMI FS8205A: two N-channel transistors with a common drain in SOT-23-6, 20 V, 6 A. Ver 2.1.
component Fs8205a(
  part: PartId = PartId {
    manufacturer: "FUXINSEMI",
    mpn: "FS8205A",
    datasheet: "https://www.lcsc.com/datasheet/lcsc_datasheet_2010271837_FUXINSEMI-FS8205A_C908265.pdf",
    source: Datasheet,
  },
  package: Package = Sot23(6),
  symbol: Symbol = Box { left: [[s1], [g1]], right: [[s2], [g2]], top: [[d]] },
  /// ds page 1, marking seen from above: S1, D, S2 below, G2, D, G1 above.
  pads: {Pin: PadId} = {s1: 1, d: [2, 5], s2: 3, g2: 4, g1: 6},
  joined: {Pin: Bool} = {d: true},
) {
  port s1: Net
  port g1: Net
  port s2: Net
  port g2: Net
  port d: Net

  out r_on: Resistance = <= 32mΩ because "ds electrical characteristics, RDS(on) at VGS = 2.5 V, max"
  out i_d: Current = 6A because "ds absolute maximum ratings, continuous drain current"
}
