/// The module and the sensor.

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

/// Espressif ESP32-C3-WROOM-02: 18 x 20 mm, the antenna in the top 6 mm. Datasheet v1.7, figure 11-1: lands 1.5 x 0.9 mm at
/// 1.5 mm pitch, and nine lands of 0.7 mm for the ground under the shield, all of them pad 19.
package Wroom02(density: Density = Nominal, style: Style = Style {}) -> [layout, body] {
  let left: [Pad; 9] = pad("{index + 1}", shape: rect(1.5mm, 0.9mm), at: (-8.75mm, 2.9mm - index * 1.5mm))
  let right: [Pad; 9] = pad("{index + 10}", shape: rect(1.5mm, 0.9mm), at: (8.75mm, -9.1mm + index * 1.5mm))
  let ground: [Pad; 9] = pad(
    "19", shape: rect(0.7mm, 0.7mm),
    at: (0.96mm + (rem(index, 3) - 1) * 1.1mm, -3.3mm + (1 - floor(index / 3)) * 1.1mm),
  )
  let carrier = body(cuboid((-9mm, -10mm, 0mm), (9mm, 10mm, 0.8mm)), material: Epoxy)
  let shield = body(cuboid((-8.2mm, -9.2mm, 0.8mm), (8.2mm, 3.8mm, 3.2mm)), material: Metal)
  let seen = rect(18mm, 20mm)
  footprint("ESP32-C3-WROOM-02")
  yard(left + right, seen, courtyard_excess(density))
  assembled(seen, pin1: true)
  silkscreen(left + right, seen, pin1: true, style: style)
}

/// Wi-Fi and Bluetooth LE with a RISC-V core and 4 MB of flash.
component Esp32c3Wroom02(
  symbol: Symbol = Box {
    left: [[en], [io0, io1, io3, io4, io5, io6, io7, io10]], right: [[usb_p, usb_n], [rxd, txd], [io2, io8, io9]],
    top: [[pwr.vcc]], bottom: [[pwr.gnd]],
  },
  part: PartId = PartId {
    manufacturer: "Espressif Systems",
    mpn: "ESP32-C3-WROOM-02-N4",
    datasheet: "https://www.espressif.com/sites/default/files/documentation/esp32-c3-wroom-02_datasheet_en.pdf",
    source: Datasheet,
  },
  package: Package = Custom(Wroom02()),
  pads: {Pin: PadId} = {
    pwr.vcc: 1, en: 2, io4: 3, io5: 4, io6: 5, io7: 6, io8: 7, io9: 8, pwr.gnd: [9, 19], io10: 10, rxd: 11, txd: 12,
    usb_n: 13, usb_p: 14, io3: 15, io2: 16, io1: 17, io0: 18,
  },
) {
  port pwr: Power { voltage: 3.0V .. 3.6V }
  port en: Net
  port io0: Net
  port io1: Net
  port io2: Net
  port io3: Net
  port io4: Net
  port io5: Net
  port io6: Net
  port io7: Net
  port io8: Net
  port io9: Net
  port io10: Net
  port rxd: Net
  port txd: Net
  port usb_p: Net
  port usb_n: Net

  require(pwr.vcc, voltage: 3.0V .. 3.6V, because: "ds recommended operating conditions, VDD33")

  out i_supply: Current = 500mA because "ds recommended operating conditions, current of the external supply"
}

/// Sensirion SHT4x: DFN with four lands of 0.5 x 0.3 mm. Datasheet version 1 of October 2020, figure 10. The die pad stays
/// unsoldered as recommended there, so it has no land.
package Sht4xPackage(density: Density = Nominal, style: Style = Style {}) -> [layout, body] {
  let left: [Pad; 2] = pad("{index + 1}", shape: rect(0.5mm, 0.3mm), at: (-0.7mm, 0.4mm - index * 0.8mm))
  let right: [Pad; 2] = pad("{index + 3}", shape: rect(0.5mm, 0.3mm), at: (0.7mm, -0.4mm + index * 0.8mm))
  let core = body(cuboid((-0.75mm, -0.75mm, 0mm), (0.75mm, 0.75mm, 0.54mm)), material: Epoxy)
  let seen = rect(1.5mm, 1.5mm)
  footprint("Sensirion_DFN-4_1.5x1.5mm_P0.8mm")
  yard(left + right, seen, courtyard_excess(density))
  assembled(seen, pin1: true)
  silkscreen(left + right, seen, pin1: true, style: style)
}

/// Humidity and temperature over I2C at the address 0x44.
component Sht40(
  symbol: Symbol = Box { left: [[sda, scl]], top: [[vdd]], bottom: [[vss]] },
  part: PartId = PartId {
    manufacturer: "Sensirion",
    mpn: "SHT40-AD1B-R3",
    datasheet: "https://www.lcsc.com/datasheet/lcsc_datasheet_2304140030_Sensirion-SHT40-AD1B-R3_C2848306.pdf",
    source: Datasheet,
  },
  package: Package = Custom(Sht4xPackage()),
  pads: {Pin: PadId} = {sda: 1, scl: 2, vdd: 3, vss: 4},
) {
  port sda: Net
  port scl: Net
  port vdd: Net is Supply
  port vss: Net is Return

  require(vdd, voltage: 1.08V .. 3.6V, because: "ds electrical specifications, VDD")
}
