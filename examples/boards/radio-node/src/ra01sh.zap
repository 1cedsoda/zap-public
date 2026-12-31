/// The radio module and the socket of its antenna.

use std::units::*
use std::electrical::*
use std::geometry::*
use std::iface::Power
use std::layout::*
use std::mech::*
use std::package::{Density, Package, PadId, Style}
use std::package::ipc::*
use std::package::drawing::*
use std::parts::PartId
use std::symbol::Symbol

/// Ai-Thinker Ra-01SH: 17 x 16 mm with half holes at 2 mm. Datasheet V1.1, "recommended module package design size": lands
/// 1.5358 x 1 mm, 13.8284 mm between the rows, and a land of 2.262 x 1.27 mm for the antenna, all with one outer edge.
package Ra01Package(density: Density = Nominal, style: Style = Style {}) -> [layout, body] {
  let ant = pad("1", shape: rect(2.262mm, 1.27mm), at: (-7.3191mm, 7mm))
  let left: [Pad; 7] = pad("{index + 2}", shape: rect(1.5358mm, 1mm), at: (-7.6821mm, 5mm - index * 2mm))
  let right: [Pad; 8] = pad("{index + 9}", shape: rect(1.5358mm, 1mm), at: (7.6821mm, -7mm + index * 2mm))
  let carrier = body(cuboid((-8mm, -8.5mm, 0mm), (8mm, 8.5mm, 0.8mm)), material: Epoxy)
  let shield = body(cuboid((-6.5mm, -7.5mm, 0.8mm), (6.5mm, 7.5mm, 3.2mm)), material: Metal)
  let seen = rect(16mm, 17mm)
  footprint("Ai-Thinker_Ra-01SH")
  yard([ant] + left + right, seen, courtyard_excess(density))
  assembled(seen, pin1: true)
  silkscreen([ant] + left + right, seen, pin1: true, style: style)
}

/// LoRa from 803 MHz to 930 MHz with an SX1262, up to +22 dBm. The datasheet names `txen` and `rxen` as inputs of the switch
/// of the antenna and gives no levels for them.
component Ra01sh(
  symbol: Symbol = Box {
    left: [[nss, sck, mosi, miso], [reset, busy, dio1, dio2, dio3], [txen, rxen]], right: [[ant]],
    top: [[pwr.vcc]], bottom: [[pwr.gnd]],
  },
  part: PartId = PartId {
    manufacturer: "Ai-Thinker",
    mpn: "Ra-01SH",
    datasheet: "https://www.lcsc.com/datasheet/lcsc_datasheet_2104011234_Ai-Thinker-Ra-01SH_C2764087.pdf",
    source: Datasheet,
  },
  package: Package = Custom(Ra01Package()),
  pads: {Pin: PadId} = {
    ant: 1, pwr.gnd: [2, 9, 16], pwr.vcc: 3, reset: 4, txen: 5, dio1: 6, dio2: 7, dio3: 8, busy: 10, rxen: 11, sck: 12,
    miso: 13, mosi: 14, nss: 15,
  },
) {
  port pwr: Power { voltage: 2.7V .. 3.6V }
  port ant: Net
  port reset: Net
  port txen: Net
  port rxen: Net
  port dio1: Net
  port dio2: Net
  port dio3: Net
  port busy: Net
  port sck: Net
  port miso: Net
  port mosi: Net
  port nss: Net

  require(pwr.vcc, voltage: 2.7V .. 3.6V, because: "ds electrical characteristics, VDD")

  out i_max: Current = 140mA because "ds features, maximum working current"
  out i_supply: Current = 200mA because "ds main parameters, what the supply has to give"
}

/// Hirose U.FL-R-SMT-1: "recommended PCB mounting pattern" of the catalog (November 2016). The signal comes from below (-y).
package UflPackage(density: Density = Nominal, style: Style = Style {}) -> [layout, body] {
  let sig = pad("1", shape: rect(1mm, 1.05mm), at: (0mm, -1.525mm))
  let shell: [Pad; 2] = pad("{index + 2}", shape: rect(1.05mm, 2.2mm), at: ((2 * index - 1) * 1.475mm, 0mm))
  let base = body(cuboid((-1.3mm, -1.3mm, 0mm), (1.3mm, 1.3mm, 0.35mm)), material: Plastic)
  let ring = body(cylinder(d: 2mm, height: 0.9mm), material: Metal, at: (0mm, 0mm, 0.35mm))
  let seen = rect(2.6mm, 2.6mm)
  footprint("U.FL_Hirose_U.FL-R-SMT-1")
  yard([sig] + shell, seen, courtyard_excess(density))
  assembled(seen)
  silkscreen([sig] + shell, seen, style: style)
}

/// A coaxial socket for 50 Ω, up to 6 GHz. The catalog wants no copper between the two lands of the shell, which a land pattern
/// cannot say: the layout of the board does.
component Ufl(
  symbol: Symbol = Box { left: [[sig]], bottom: [[shell]] },
  part: PartId = PartId {
    manufacturer: "Hirose",
    mpn: "U.FL-R-SMT-1(80)",
    datasheet: "https://www.lcsc.com/datasheet/lcsc_datasheet_1811091710_HRS-Hirose-U-FL-R-SMT-1-80_C88374.pdf",
    source: Datasheet,
  },
  package: Package = Custom(UflPackage()),
  pads: {Pin: PadId} = {sig: 1, shell: [2, 3]},
) {
  port sig: Net
  port shell: Net
}
