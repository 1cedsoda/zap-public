/// Parts that several of the boards beside this package use. Every value is from the datasheet the part names, as LCSC serves
/// it (December 2026).

use std::units::*
use std::electrical::*
use std::model::{stores, rectifies}
use std::package::{Package, PadId}
use std::parts::PartId
use std::symbol::Symbol
use ./packages::TactSwitch

/// Kangnex WJ500V-5.08: a screw terminal block for 22 to 12 AWG. `pin[0]` is at the left, seen from the wires.
component Wj500v(
  n: Int = 2,
  symbol: Symbol = Connector,
  part: PartId = PartId {
    manufacturer: "Ningbo Kangnex Elec",
    mpn: "WJ500V-5.08-{n}P",
    datasheet: "https://www.lcsc.com/datasheet/lcsc_datasheet_1912251636_Ningbo-Kangnex-Elec-WJ500V-5-08-2P_C8465.pdf",
    source: Datasheet,
  },
  package: Package = ScrewTerminal(n),
) {
  port pin: [Net; n]

  /// The lower of the two ratings, UL.
  out i_rated: Current = 10A because "ds electrical, rated current (UL)"
  out v_rated: Voltage = 300V because "ds electrical, rated voltage (UL)"
}

/// Diodes Incorporated B340A: a 40 V, 3 A Schottky rectifier in SMA. Datasheet DS30891 Rev. 17-2.
component B340a(
  symbol: Symbol = Schottky,
  part: PartId = PartId {
    manufacturer: "Diodes Incorporated",
    mpn: "B340A-13-F",
    datasheet: "https://www.diodes.com/assets/Datasheets/ds30891.pdf",
    source: Datasheet,
  },
  package: Package = Sma,
  pads: {Pin: PadId} = {cathode: 1, anode: 2},
) {
  port anode: Net
  port cathode: Net

  rectifies(anode, cathode, forward: v_f, at: i_f, breakdown: >= v_rrm)

  out v_rrm: Voltage = 40V because "ds maximum ratings, peak repetitive reverse voltage"
  out i_f: Current = 3A because "ds maximum ratings, average rectified output current at a terminal of 100 °C"
  out v_f: Voltage = <= 500mV because "ds electrical characteristics, VF at 3 A, max"
}

/// Lite-On LTST-C191KRKT: a red LED in 0603, the red sister of std's `LtstC191kgkt`. Pad 1 is the cathode. Datasheet
/// BNS-OD-C131/A4.
component LtstC191krkt(
  symbol: Symbol = Led,
  part: PartId = PartId {
    manufacturer: "Lite-On",
    mpn: "LTST-C191KRKT",
    datasheet: "https://www.lcsc.com/datasheet/lcsc_datasheet_2410121613_Lite-On-LTST-C191KRKT_C125099.pdf",
    source: Datasheet,
  },
  package: Package = ChipCap(I0603),
  height: Length = 0.55mm,
  pads: {Pin: PadId} = {cathode: 1, anode: 2},
) {
  port anode: Net
  port cathode: Net

  rectifies(anode, cathode, forward: v_f, at: 20mA)

  /// At 20 mA; the datasheet states no lower limit but the typical 2.0 V.
  out v_f: Voltage = <= 2.4V because "ds electrical optical characteristics, VF at 20 mA"
  out i_f_max: Current = 30mA because "ds absolute maximum ratings, DC forward current"
}
/// JST S2B-PH-SM4-TB: a shrouded header for the two wires of a cell. The two mounting pads carry no net.
component S2bPhSm4(
  symbol: Symbol = Connector,
  part: PartId = PartId {
    manufacturer: "JST",
    mpn: "S2B-PH-SM4-TB(LF)(SN)",
    datasheet: "https://www.lcsc.com/datasheet/lcsc_datasheet_2102031704_JST-S2B-PH-SM4-TB-LF-SN_C295747.pdf",
    source: Datasheet,
  },
  package: Package = JstPhSide(2),
  unconnected: PadId = ["M1", "M2"],
) {
  port pin: [Net; 2]

  out i_rated: Current = 2A because "ds specifications, current rating with AWG 24"
}
/// ROQANG RVT1V101M0607: 100 µF, 35 V aluminum electrolytic, 6.3 x 7.7 mm, 105 °C.
component Rvt1v101(
  symbol: Symbol = PolarizedCapacitor,
  part: PartId = PartId {
    manufacturer: "ROQANG",
    mpn: "RVT1V101M0607",
    datasheet: "https://wmsc.lcsc.com/wmsc/upload/file/pdf/v2/lcsc/2304140030_ROQANG-RVT1V101M0607_C72478.pdf",
    source: Datasheet,
  },
  package: Package = AluminumCan {
    diameter: 6.3mm, height: 7.7mm, base: 6.6mm, gap: 2.2mm ± 0.2mm, terminal: 2.4mm ± 0.2mm, lead: 0.5mm .. 0.8mm,
  },
  pads: {Pin: PadId} = {pos: 1, neg: 2},
) {
  port pos: Net
  port neg: Net

  require(pos, voltage: <= v_rated, level: abs_max, because: "ds ratings, 35 V (1V)")
  // tan δ of at most 0.16 at 120 Hz for 35 V (ds table) is 0.16 / (2 π 120 Hz 100 µF) = 2.1 Ω.
  stores(pos, neg, capacitance: value, series: 0Ω .. 2.2Ω)

  out value: Capacitance = 100µF ± 20% because "part number, tolerance code M"
  out v_rated: Voltage = 35V because "part number, voltage code 1V"
  /// At 120 Hz and 105 °C.
  out i_ripple: Current = 87mA because "ds table of sizes, 100 µF at 35 V, 6.3 x 7.7"
}
/// XKB TS-1187A-B-A-B: a tact switch, 160 gf, 1.5 mm high. Drawing A0.
component Ts1187(
  symbol: Symbol = Box { left: [[a]], right: [[b]] },
  part: PartId = PartId {
    manufacturer: "XKB Connection",
    mpn: "TS-1187A-B-A-B",
    datasheet: "https://www.lcsc.com/datasheet/lcsc_datasheet_2304140030_XKB-Connection-TS-1187A-B-A-B_C318884.pdf",
    source: Datasheet,
  },
  package: Package = Custom(TactSwitch(height: 1.5mm)),
  pads: {Pin: PadId} = {a: [1, 2], b: [3, 4]},
) {
  port a: Net
  port b: Net

  out i_rated: Current = 50mA because "ds specification, contact rating"
  out v_rated: Voltage = 12V because "ds specification, contact rating"
}
