/// Texas Instruments ISO1050DUB with its land pattern.

use std::units::*
use std::electrical::*
use std::geometry::*
use std::layout::*
use std::mech::*
use std::package::{Density, Package, PadId, Style}
use std::package::ipc::*
use std::package::drawing::*
use std::package::gullwing::in_two_rows
use std::parts::PartId
use std::symbol::Symbol

/// DUB (R-PDSO-G8): eight leads at 2.54 mm on a body of 6.57 x 9.5 mm. Lands as TI's example board layout 4211282/A: 3.0 x
/// 0.8 mm, the rows 9.6 mm apart.
package DubPackage(density: Density = Nominal, style: Style = Style {}) -> [layout, body] {
  let pads: [Pad; 8] = pad("{index + 1}", shape: rounded(3mm, 0.8mm), at: in_two_rows(index, 8, 2.54mm, 4.8mm))
  let core = body(cuboid((-3.3mm, -4.75mm, 0.4mm), (3.3mm, 4.75mm, 4.85mm)), material: Epoxy)
  let leads: [Body; 8] = body(
    cuboid(
      (pads[index].at[0] - 1.1mm, pads[index].at[1] - 0.23mm, 0mm), (pads[index].at[0] + 0.45mm, pads[index].at[1] + 0.23mm, 0.3mm),
    ),
    material: Metal,
  )
  let seen = rect(6.6mm, 9.5mm)
  footprint("SOP-8_6.6x9.5mm_P2.54mm")
  yard(pads, seen, courtyard_excess(density))
  assembled(seen, pin1: true)
  silkscreen(pads, seen, pin1: true, style: style)
}

/// TI ISO1050DUB: a CAN transceiver whose bus side is isolated from its logic side, 2500 V rms for a minute. Datasheet
/// SLLS983 (June 2009, revised 2013), as LCSC serves it.
component Iso1050Dub(
  part: PartId = PartId {
    manufacturer: "Texas Instruments",
    mpn: "ISO1050DUBR",
    datasheet: "https://www.lcsc.com/datasheet/lcsc_datasheet_1811121615_Texas-Instruments-ISO1050DUBR_C16428.pdf",
    source: Datasheet,
  },
  package: Package = Custom(DubPackage()),
  symbol: Symbol = Box { left: [[vcc1], [txd, rxd], [gnd1]], right: [[vcc2], [canh, canl], [gnd2]] },
  pads: {Pin: PadId} = {vcc1: 1, rxd: 2, txd: 3, gnd1: 4, gnd2: 5, canl: 6, canh: 7, vcc2: 8},
) {
  port vcc1: Net is Supply
  port gnd1: Net is Return
  port txd: Net is Input
  port rxd: Net is Output
  port vcc2: Net is Supply
  port gnd2: Net is Return
  port canh: Net
  port canl: Net

  require([vcc1, vcc2], voltage: -0.5V .. 6V, level: abs_max, because: "ds absolute maximum ratings, VCC1, VCC2")
  require(vcc1, voltage: 3V .. 5.5V, because: "ds recommended operating conditions, VCC1")
  require(vcc2, voltage: 4.75V .. 5.25V, because: "ds recommended operating conditions, VCC2")
}
