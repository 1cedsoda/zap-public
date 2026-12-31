/// The parts of this board, each from the datasheet LCSC serves.

use std::units::*
use std::electrical::*
use std::model::{resists, rectifies}
use std::package::{Package, PadId}
use std::parts::PartId
use std::symbol::Symbol
use ./packages::LeadedBox

/// Hi-Link HLK-PM01: an isolated supply from 85 V to 265 V AC to 5 V, 600 mA. Its datasheet asks for a slow fuse of 1 A and a
/// varistor 10D561K in front of it.
component HlkPm01(
  part: PartId = PartId {
    manufacturer: "HI-LINK",
    mpn: "HLK-PM01",
    datasheet: "https://www.lcsc.com/datasheet/lcsc_datasheet_2409141600_HI-LINK-HLK-PM01_C209903.pdf",
    source: Datasheet,
  },
  /// ds 11, dimensions: leads of 0.8 mm.
  package: Package = Custom(LeadedBox(
    name: "HLK-PM01", leads: [(-14.7mm, 2.5mm), (-14.7mm, -2.5mm), (14.7mm, 7.7mm), (14.7mm, -7.7mm)], drill: 1.1mm,
    land: 2.2mm, width: 34mm, length: 20mm, height: 15mm,
  )),
  symbol: Symbol = Box { left: [[l], [n]], right: [[vout], [gnd]] },
  pads: {Pin: PadId} = {l: 1, n: 2, gnd: 3, vout: 4},
) {
  port l: Net
  port n: Net
  port vout: Net
  port gnd: Net is Return

  require(l, voltage: -375V .. 375V, because: "ds 5.1, input voltage range up to 265 V AC, as a peak")
  provide(vout, voltage: 5V ± 4%, current: <= 600mA, because: "ds 5.3, full-load rated output voltage")
  vout.voltage = 5V ± 4%
}

/// Ningbo Songle SRD-05VDC-SL-C: one changeover contact, 10 A at 250 V AC. Between coil and contacts it is tested with
/// 1500 V AC for a minute: that is no reinforced insulation.
component Srd05(
  part: PartId = PartId {
    manufacturer: "Ningbo Songle Relay",
    mpn: "SRD-05VDC-SL-C",
    datasheet: "https://www.lcsc.com/datasheet/lcsc_datasheet_2304140030_Ningbo-Songle-Relay-SRD-05VDC-SL-C_C35449.pdf",
    source: Datasheet,
  },
  /// ds page 2, mounting holes: five of 1.3 mm. The drawing shows the bottom; here it is seen from above.
  package: Package = Custom(LeadedBox(
    name: "Relay_SRD", leads: [(-6.2mm, 6mm), (-6.2mm, -6mm), (8mm, 0mm), (6mm, 6mm), (6mm, -6mm)], drill: 1.3mm,
    land: 2.5mm, width: 19.2mm, length: 15.6mm, height: 15.8mm,
  )),
  symbol: Symbol = Box { left: [[coil_a], [coil_b]], right: [[no], [com], [nc_contact]] },
  pads: {Pin: PadId} = {no: 1, nc_contact: 2, com: 3, coil_a: 4, coil_b: 5},
) {
  port coil_a: Net
  port coil_b: Net
  port com: Net
  port no: Net
  port nc_contact: Net

  resists(coil_a, coil_b, resistance: r_coil)

  out r_coil: Resistance = 70Ω ± 10% because "ds coil data, 05, type L"
  /// Of the rated 5 V.
  out v_pull_in: Voltage = <= 3.75V because "ds coil data, pull-in voltage, 75 % max"
}

/// Littelfuse 392 1100: a slow fuse of 1 A, 250 V AC, with leads (TE5).
component Fuse392(
  part: PartId = PartId {
    manufacturer: "Littelfuse",
    mpn: "39211000000",
    datasheet: "https://www.lcsc.com/datasheet/lcsc_datasheet_2304140030_Littelfuse-39211000000_C99566.pdf",
    source: Datasheet,
  },
  /// ds dimensions: 8.5 x 4 x 8 mm, holes of 1 mm at 5.08 mm.
  package: Package = Custom(LeadedBox(
    name: "Fuse_TE5", leads: [(-2.54mm, 0mm), (2.54mm, 0mm)], drill: 1mm, land: 2mm, width: 8.5mm, length: 4mm, height: 8mm,
  )),
  symbol: Symbol = Box { left: [[a]], right: [[b]] },
  pads: {Pin: PadId} = {a: 1, b: 2},
) {
  port a: Net
  port b: Net

  resists(a, b, resistance: r_cold)

  out r_cold: Resistance = 71.5mΩ because "ds electrical characteristics, 1.00 A, nominal cold resistance"
}

/// Hongzhi 10D561K: a varistor for 350 V AC, 10 mm.
component Varistor10d561(
  part: PartId = PartId {
    manufacturer: "Hongzhi Elec",
    mpn: "10D561K",
    datasheet: "https://www.lcsc.com/datasheet/lcsc_datasheet_2304140030_Hongzhi-Elec-10D561K_C113236.pdf",
    source: Datasheet,
  },
  /// ds dimension: 12 mm wide, 9 mm thick, 15 mm high; leads of 0.8 mm at 7.5 mm.
  package: Package = Custom(LeadedBox(
    name: "Varistor_10D", leads: [(-3.75mm, 0mm), (3.75mm, 0mm)], drill: 1.1mm, land: 2.2mm, width: 12mm, length: 9mm,
    height: 15mm,
  )),
  symbol: Symbol = Box { left: [[a]], right: [[b]] },
  pads: {Pin: PadId} = {a: 1, b: 2},
) {
  port a: Net
  port b: Net

  out v_varistor: Voltage = 504V .. 616V because "ds table, varistor voltage at 1 mA"
}

/// Alpha & Omega AO3400A: an N-channel transistor for 30 V in SOT-23.
component Ao3400a(
  part: PartId = PartId {
    manufacturer: "Alpha & Omega Semicon",
    mpn: "AO3400A",
    datasheet: "https://www.lcsc.com/datasheet/lcsc_datasheet_1811081213_Alpha---Omega-Semicon-AO3400A_C20917.pdf",
    source: Datasheet,
  },
  package: Package = Sot23(3),
  symbol: Symbol = Nmos,
  pads: {Pin: PadId} = {gate: 1, source: 2, drain: 3},
) {
  port gate: Net
  port source: Net
  port drain: Net

  out v_ds: Voltage = 30V because "ds absolute maximum ratings, VDS"
  out r_on: Resistance = <= 48mΩ because "ds electrical characteristics, RDS(ON) at VGS = 2.5 V, max"
}

/// Diodes Incorporated 1N4148W in SOD-123.
component D1n4148w(
  symbol: Symbol = Diode,
  part: PartId = PartId {
    manufacturer: "Diodes Incorporated",
    mpn: "1N4148W-7-F",
    datasheet: "https://www.diodes.com/assets/Datasheets/ds30086.pdf",
    source: Datasheet,
  },
  package: Package = Sod123,
  pads: {Pin: PadId} = {cathode: 1, anode: 2},
) {
  port anode: Net
  port cathode: Net

  rectifies(anode, cathode, forward: <= 1.25V, at: 150mA, breakdown: >= 100V)

  out i_f: Current = 300mA because "ds maximum ratings, forward continuous current"
}
