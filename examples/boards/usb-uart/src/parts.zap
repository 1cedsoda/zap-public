/// The converter and the transistors of its reset circuit.

use std::units::*
use std::electrical::*
use std::package::{Package, PadId}
use std::parts::PartId
use std::symbol::Symbol

/// WCH CH340C: USB to serial with its own clock, in SOP-16. Here with 3.3 V on `vcc` and `v3`. Datasheet version 3C.
component Ch340c(
  symbol: Symbol = Box {
    left: [[dp, dm]], right: [[txd, rxd], [rts_n, dtr_n], [cts_n, dsr_n, ri_n, dcd_n], [out_n, r232]], top: [[vcc, v3]],
    bottom: [[gnd]],
  },
  part: PartId = PartId {
    manufacturer: "WCH",
    mpn: "CH340C",
    datasheet: "https://www.lcsc.com/datasheet/lcsc_datasheet_2406191656_WCH-Jiangsu-Qin-Heng-CH340C_C84681.pdf",
    source: Datasheet,
  },
  package: Package = Soic(16),
  pads: {Pin: PadId} = {
    gnd: 1, txd: 2, rxd: 3, v3: 4, dp: 5, dm: 6, out_n: 8, cts_n: 9, dsr_n: 10, ri_n: 11, dcd_n: 12, dtr_n: 13, rts_n: 14,
    r232: 15, vcc: 16,
  },
  unconnected: PadId = 7,
) {
  port vcc: Net is Supply
  port v3: Net
  port gnd: Net is Return
  port dp: Net
  port dm: Net
  port txd: Net
  port rxd: Net
  port rts_n: Net
  port dtr_n: Net
  port cts_n: Net
  port dsr_n: Net
  port ri_n: Net
  port dcd_n: Net
  port out_n: Net
  port r232: Net

  require(vcc, voltage: -0.5V .. 6V, level: abs_max, because: "ds 6.1, VCC")
  require(vcc, voltage: 3.1V .. 3.6V, because: "ds 6.3, VCC with V3 connected to it, CH340C")

  out i_supply: Current = <= 12mA because "ds 6.3, ICC"
}

/// Diodes Incorporated MMBT3904: an NPN transistor for 40 V and 200 mA in SOT-23. Datasheet DS30036 Rev. 27-2.
component Mmbt3904(
  symbol: Symbol = Npn,
  part: PartId = PartId {
    manufacturer: "Diodes Incorporated",
    mpn: "MMBT3904-7-F",
    datasheet: "https://www.lcsc.com/datasheet/lcsc_datasheet_2412251154_Diodes-Incorporated-MMBT3904-7-F_C94514.pdf",
    source: Datasheet,
  },
  package: Package = Sot23(3),
  pads: {Pin: PadId} = {base: 1, emitter: 2, collector: 3},
) {
  port base: Net
  port emitter: Net
  port collector: Net

  out v_ceo: Voltage = 40V because "ds absolute maximum ratings, VCEO"
  out i_c: Current = 200mA because "ds absolute maximum ratings, IC"
}
