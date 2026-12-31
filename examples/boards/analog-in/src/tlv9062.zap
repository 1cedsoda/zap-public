/// Texas Instruments TLV9062 in SOIC-8.

use std::units::*
use std::electrical::*
use std::active::OpampChannel
use std::package::{Package, PadId}
use std::parts::PartId
use std::symbol::Symbol

/// Two amplifiers whose inputs and outputs reach both rails, 1.8 V to 5.5 V, 10 MHz. Datasheet SBOS839I (May 2019).
component Tlv9062(
  symbol: Symbol = OpAmp { units: 2 },
  part: PartId = PartId {
    manufacturer: "Texas Instruments",
    mpn: "TLV9062IDR",
    datasheet: "https://www.lcsc.com/datasheet/lcsc_datasheet_2304140030_Texas-Instruments-TLV9062IDR_C398355.pdf",
    source: Datasheet,
  },
  package: Package = Soic(8),
  pads: {Pin: PadId} = {
    ch[0].out: 1, ch[0].in_n: 2, ch[0].in_p: 3, v_neg: 4, ch[1].in_p: 5, ch[1].in_n: 6, ch[1].out: 7, v_pos: 8,
  },
) {
  port ch: [OpampChannel; 2]
  port v_pos: Net is Supply
  port v_neg: Net is Return

  swappable(ch)

  require(v_pos, voltage: 0V .. 6V, level: abs_max, because: "ds 8.1 absolute maximum ratings, supply voltage")
  require(v_pos, voltage: 1.8V .. 5.5V, because: "ds 8.3 recommended operating conditions, VS")

  out v_os: Voltage = -2mV .. 2mV because "ds 8.7, input offset voltage at -40 °C to 125 °C"
}
