/// The controller, the transceiver and the protector of the bus.

use std::units::*
use std::electrical::*
use std::iface::Power
use std::package::{Package, PadId}
use std::parts::PartId
use std::symbol::Symbol

/// STMicroelectronics STM32G030F6P6 in TSSOP-20. Several pads carry more than one port; each pin is named after the port this
/// board uses, or the first one. Datasheet DS12991 Rev 3: figure 5 and tables 12, 18 and 21.
component Stm32g030f6(
  symbol: Symbol = Box {
    left: [[nrst], [pa0, pa1, pa2, pa3], [pa4, pa5, pa6, pa7]], right: [[pa13, pa14], [pb0, pa11, pa12], [pb3, pb7, pb9, pc15]],
    top: [[pwr.vcc]], bottom: [[pwr.gnd]],
  },
  part: PartId = PartId {
    manufacturer: "STMicroelectronics",
    mpn: "STM32G030F6P6TR",
    datasheet: "https://www.lcsc.com/datasheet/lcsc_datasheet_2304140030_STMicroelectronics-STM32G030F6P6TR_C529330.pdf",
    source: Datasheet,
  },
  package: Package = Tssop(20),
  pads: {Pin: PadId} = {
    pb7: 1, pb9: 2, pc15: 3, pwr.vcc: 4, pwr.gnd: 5, nrst: 6, pa0: 7, pa1: 8, pa2: 9, pa3: 10, pa4: 11, pa5: 12, pa6: 13,
    pa7: 14, pb0: 15, pa11: 16, pa12: 17, pa13: 18, pa14: 19, pb3: 20,
  },
) {
  port pwr: Power { voltage: 2V .. 3.6V }
  port nrst: Net
  port pa0: Net can [Gpio, Adc]
  /// USART2_RTS_DE_CK, the direction of a transceiver.
  port pa1: Net can [Gpio, Adc]
  port pa2: Net can [UART(2).tx, Gpio, Adc]
  port pa3: Net can [UART(2).rx, Gpio, Adc]
  port pa4: Net can [Gpio, Adc]
  port pa5: Net can [Gpio, Adc]
  port pa6: Net can [Gpio, Adc]
  port pa7: Net can [Gpio, Adc]
  port pb0: Net can [Gpio, Adc]
  port pa11: Net can [Gpio]
  port pa12: Net can [Gpio]
  /// SWDIO.
  port pa13: Net can [Gpio]
  /// SWCLK and BOOT0.
  port pa14: Net can [Gpio]
  port pb3: Net can [Gpio]
  port pb7: Net can [I2C(1).sda, Gpio, Adc]
  port pb9: Net can [I2C(1).sda, Gpio]
  port pc15: Net can [Gpio]

  require(pwr.vcc, voltage: -0.3V .. 4V, level: abs_max, because: "ds table 18, VDD")
  require(pwr.vcc, voltage: 2V .. 3.6V, because: "ds table 21, VDD/DDA")
}

/// Texas Instruments SN65HVD75: RS-485 at 3.3 V, up to 20 Mbps, 213 nodes. Datasheet SLLSE11H (March 2019).
component Sn65hvd75(
  symbol: Symbol = Box { left: [[d, de, re_n, r]], right: [[a, b]], top: [[pwr.vcc]], bottom: [[pwr.gnd]] },
  part: PartId = PartId {
    manufacturer: "Texas Instruments",
    mpn: "SN65HVD75DR",
    datasheet: "https://www.lcsc.com/datasheet/lcsc_datasheet_1810181621_Texas-Instruments-SN65HVD75DR_C57928.pdf",
    source: Datasheet,
  },
  package: Package = Soic(8),
  pads: {Pin: PadId} = {r: 1, re_n: 2, de: 3, d: 4, pwr.gnd: 5, a: 6, b: 7, pwr.vcc: 8},
) {
  port pwr: Power { voltage: 3V .. 3.6V }
  port r: Net
  port re_n: Net
  port de: Net
  port d: Net
  port a: Net
  port b: Net

  require(pwr.vcc, voltage: -0.5V .. 5V, level: abs_max, because: "ds 7.1 absolute maximum ratings, VCC")
  require(pwr.vcc, voltage: 3V .. 3.6V, because: "ds 7.3 recommended operating conditions, VCC")

  out v_bus: Voltage = -7V .. 12V because "ds 7.3 recommended operating conditions, VI"
}

/// ProTek PSM712: two suppressors for the -7 V to 12 V of RS-485, against ground on pin 3. Datasheet 05094.R8.
component Psm712(
  symbol: Symbol = Box { left: [[line[0], line[1]]], bottom: [[gnd]] },
  part: PartId = PartId {
    manufacturer: "ProTek Devices",
    mpn: "PSM712-LF-T7",
    datasheet: "https://www.lcsc.com/datasheet/lcsc_datasheet_1811061632_ProTek-Devices-PSM712-LF-T7_C32677.pdf",
    source: Datasheet,
  },
  package: Package = Sot23(3),
  pads: {Pin: PadId} = {line[0]: 1, line[1]: 2, gnd: 3},
) {
  port line: [Net; 2]
  port gnd: Net

  out v_rwm: Voltage = -7V .. 12V because "ds electrical characteristics, rated stand-off voltage of pins 3-1 and 1-3"
}
