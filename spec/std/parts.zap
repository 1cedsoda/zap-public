/// Curated manufacturer parts of language 0.4, as `std/parts.zap` has them: number, package, pin-to-pad map,
/// ratings, and what each pin can be. Values carry the datasheet section they come from (`because`).

use std::units::*
use std::electrical::*
use std::design::*
use std::model::{regulates, resists, induces, rectifies, blocks, stores, draws, contacts}
use std::package::{Package, ChipSize, Land, PadId}
use std::symbol::Symbol
use std::iface::{Power, I2C, DiffPair}
use std::connector::UsbCPin

/// Where a part's data comes from.
enum Source {
  /// Every value was checked against the cited datasheet.
  Datasheet,
  /// Written from memory or a secondary source; check against the datasheet before ordering.
  Unverified,
}

/// One orderable manufacturer part.
struct PartId {
  manufacturer: String,
  /// The manufacturer part number as ordered (with packaging suffix).
  mpn: String,
  /// Where the datasheet is.
  datasheet: String = "",
  source: Source = Unverified,
}

// ---- power ---------------------------------------------------------------------------------------------------

/// Diodes Inc. AP2112K-3.3: a 3.3 V, 600 mA LDO regulator in SOT-23-5 with an active-high enable. Pin 4 is not
/// connected. Datasheet DS39724 Rev. 2-2 (June 2017); it states no lower absolute limit and none for EN.
component Ap2112k33(
  part: PartId = PartId {
    manufacturer: "Diodes Incorporated",
    mpn: "AP2112K-3.3TRG1",
    datasheet: "https://www.diodes.com/assets/Datasheets/AP2112.pdf",
    source: Datasheet,
  },
  package: Package = Sot23(5),
  /// ds "SOT25 suggested pad layout": Z 3.20, G 1.60, X 0.55 (Y 0.80).
  land: Land = Land { z: 3.2mm, g: 1.6mm, x: 0.55mm },
  pads: {Pin: PadId} = {vin: 1, gnd: 2, en: 3, vout: 5},
  unconnected: PadId = 4,
) {
  port vin: Net
  port vout: Net
  port gnd: Net
  port en: Net

  require(vin, voltage: <= 6.5V, level: abs_max, because: "ds absolute maximum ratings, VCC")
  require(vin, voltage: 2.5V .. 6V, because: "ds recommended operating conditions")
  provide(vout, voltage: 3.3V ± 1.5%, current: <= 600mA, because: "ds features")
  vout.voltage = v_out
  regulates(vin, vout, gnd, voltage: v_out, quiescent: i_q, dropout: v_dropout, limit: i_out_max)

  out v_out: Voltage = 3.3V ± 1.5% because "ds electrical characteristics, output voltage accuracy"
  out i_out_max: Current = 600mA because "ds features; electrical characteristics, IOUT"
  /// Dropout at 600 mA.
  out v_dropout: Voltage = <= 400mV because "ds electrical characteristics, dropout at 600 mA, max"
  /// Quiescent current.
  out i_q: Current = Range { min: 0A, max: 80µA, nominal: 55µA } because "ds electrical characteristics, quiescent current, typical and maximum"
}

/// TECH PUBLIC AP2112K-3.3TRG1 (LCSC C23380830): another maker's regulator under the number of the Diodes part, on the
/// same pins (VIN 1, GND 2, EN 3, NC 4, VOUT 5; page 2). It works up to 5.5 V where the other one goes to 6 V, and its
/// output is wider. Datasheet "AP2112K Series", 9 pages (LCSC's copy, PDF of 2024-06-25), pages as in the file. It
/// characterises at 25 °C only, states typical values for dropout and ground current, and recommends no land pattern.
component Ap2112k33TechPublic(
  part: PartId = PartId {
    manufacturer: "TECH PUBLIC",
    mpn: "AP2112K-3.3TRG1",
    datasheet: "https://datasheet.lcsc.com/datasheet/pdf/6334215d19505e864d16d9e12e383172.pdf",
    source: Datasheet,
  },
  package: Package = Sot23(5),
  /// The lands of the Diodes part: the leads (ds page 9: 2.65 to 2.95 mm across, foot 0.3 to 0.6 mm, 0.3 to 0.5 mm
  /// wide) stand on them.
  land: Land = Land { z: 3.2mm, g: 1.6mm, x: 0.55mm },
  pads: {Pin: PadId} = {vin: 1, gnd: 2, en: 3, vout: 5},
  unconnected: PadId = 4,
) for Ap2112k33 {
  port vin: Net
  port vout: Net
  port gnd: Net
  port en: Net

  require(vin, voltage: -0.3V .. 6.5V, level: abs_max, because: "ds page 2, absolute maximum ratings, VIN")
  require(vin, voltage: 1.2V .. 5.5V, because: "ds page 3, supply voltage VIN")
  require(en, voltage: -0.3V .. 6V, level: abs_max, because: "ds page 2, absolute maximum ratings, EN")
  provide(vout, voltage: 3.3V ± 2%, current: <= 600mA, because: "ds page 1, features")
  vout.voltage = v_out
  regulates(vin, vout, gnd, voltage: v_out, quiescent: i_q, dropout: v_dropout, limit: i_out_max)

  out v_out: Voltage = 3.3V ± 2% because "ds page 3, DC output voltage accuracy, at 0.1 mA"
  out i_out_max: Current = 600mA because "ds page 1, features"
  /// Dropout at 600 mA. The datasheet states no maximum, so only a typical value stands here.
  out v_dropout: Voltage = Range { nominal: 320mV } because "ds page 3, dropout voltage at 600 mA, VOUT >= 3 V, typical"
  /// Quiescent current. The datasheet states no maximum either.
  out i_q: Current = Range { nominal: 10µA } because "ds page 3, ground current without load, typical"
}
/// Texas Instruments TPS563201: a 4.5 V to 17 V, 3 A synchronous step-down converter in SOT-23-6 with an
/// external feedback divider and a bootstrap capacitor from `bst` to `sw`. Datasheet SLVSD90B (revised
/// September 2024).
component Tps563201(
  part: PartId = PartId {
    manufacturer: "Texas Instruments",
    mpn: "TPS563201DDCR",
    datasheet: "https://www.ti.com/lit/ds/symlink/tps563201.pdf",
    source: Datasheet,
  },
  package: Package = Sot23(6),
  /// ds DDC0006A example board layout: lands 1.1 x 0.6 mm, rows 2.7 mm apart.
  land: Land = Land { z: 3.8mm, g: 1.6mm, x: 0.6mm },
  pads: {Pin: PadId} = {gnd: 1, sw: 2, vin: 3, fb: 4, en: 5, bst: 6},
) {
  port vin: Net
  port sw: Net
  port fb: Net
  port gnd: Net
  port en: Net
  port bst: Net

  require(vin, voltage: -0.3V .. 19V, level: abs_max, because: "ds 6.1 absolute maximum ratings")
  require(vin, voltage: 4.5V .. 17V, because: "ds 6.3 recommended operating conditions")
  require(en, voltage: -0.3V .. 19V, level: abs_max, because: "ds 6.1 absolute maximum ratings")
  require(en, voltage: -0.1V .. 17V, because: "ds 6.3 recommended operating conditions")
  require(bst, voltage: -0.3V .. 25V, level: abs_max, because: "ds 6.1 absolute maximum ratings, VBST")
  require(fb, voltage: -0.3V .. 6V, level: abs_max, because: "ds 6.1 absolute maximum ratings, VFB")

  out i_out_max: Current = 3A because "ds features"
  /// Feedback reference voltage.
  out v_fb: Voltage = Range { min: 749mV, max: 787mV, nominal: 768mV } because "ds 6.5, VFB, continuous mode"
  /// Switching frequency; the datasheet states only a typical value.
  out f_sw: Frequency = Range { nominal: 580kHz } because "ds 6.5, fSW, typical"
  /// What it takes itself while it runs without a load. It states no model: what it takes besides follows from its load
  /// through the inductor, and `std::model` has no converter that switches.
  out i_q: Current = Range { min: 0A, max: 200µA, nominal: 120µA } because "ds 6.5, operating non-switching supply current"
}

// ---- microcontroller and memory ------------------------------------------------------------------------------

/// Raspberry Pi RP2040: dual Cortex-M0+ microcontroller in QFN-56 (7 x 7 mm, 0.4 mm pitch, exposed pad as
/// ground). Boots from an external QSPI flash; a 12 MHz crystal on `xin`/`xout`; its 1.1 V core supply
/// `dvdd` comes from the internal regulator (`vreg_vin` in, `vreg_vout` out, wired by the design).
/// `pwr` is IOVDD and ground. `testen` goes to ground. Each GPIO lists its functions (`F1` to `F3`
/// and SIO of the datasheet's function table; PWM, PIO and clocks are on every pin and not listed).
/// Datasheet "RP2040 Datasheet" (build 4c5ccacb2c2f, 2026-11-19): pin list 1.4.2 and 5.5.2, function
/// table 1.4.3, supplies 5.6 (table 655), regulator 2.10, footprint 5.1.2.
///
/// What it draws depends on the program. The datasheet has no absolute maximum, only averages measured on nine devices of
/// all process corners (5.7.2, table 658): `i_core`, `i_io` and `i_usb` are the busiest of those, and a design whose program
/// does more adds a `draws` of its own. What GPIOs drive runs through IOVDD too and is not in `i_io`. For ADC_AVDD the datasheet has
/// no figure.
component Rp2040(
  part: PartId = PartId {
    manufacturer: "Raspberry Pi",
    mpn: "RP2040",
    datasheet: "https://datasheets.raspberrypi.com/rp2040/rp2040-datasheet.pdf",
    source: Datasheet,
  },
  package: Package = Qfn { pins: 56, body: 7mm, pitch: 0.4mm, ep: 3.2mm },
  /// ds 5.1.2 recommended PCB footprint: lands 0.875 x 0.2 mm, 7.75 mm across, 6.0 mm between the rows.
  land: Land = Land { z: 7.75mm, g: 6mm, x: 0.2mm },
  /// JLCPCB's library footprint (LQFN-56_L7.0-W7.0-P0.4-EP, C2040) has pin 1 where ours has it, not
  /// turned like the usual QFN entry of the CPL table: checked pad by pad against the EasyEDA library.
  cpl_rotation: Int = 0,
  symbol: Symbol = Box {
    left: [[xin, xout], [run], [swclk, swdio], [usb.p, usb.n],
      [qspi_ss, qspi_sclk, qspi_sd0, qspi_sd1, qspi_sd2, qspi_sd3]],
    right: [[gpio0, gpio1, gpio2, gpio3, gpio4, gpio5, gpio6, gpio7],
      [gpio8, gpio9, gpio10, gpio11, gpio12, gpio13, gpio14, gpio15],
      [gpio16, gpio17, gpio18, gpio19, gpio20, gpio21, gpio22, gpio23, gpio24, gpio25],
      [gpio26, gpio27, gpio28, gpio29]],
    top: [[pwr.vcc, usb_vdd, adc_avdd], [vreg_vin, vreg_vout, dvdd]],
    bottom: [[pwr.gnd, testen]],
  },
  pads: {Pin: PadId} = {
    pwr.vcc: [1, 10, 22, 33, 42, 49], pwr.gnd: 57, dvdd: [23, 50], testen: 19, xin: 20, xout: 21, swclk: 24,
    swdio: 25, run: 26, adc_avdd: 43, vreg_vin: 44, vreg_vout: 45, usb.n: 46, usb.p: 47, usb_vdd: 48, qspi_sd3: 51,
    qspi_sclk: 52, qspi_sd0: 53, qspi_sd2: 54, qspi_sd1: 55, qspi_ss: 56, gpio0: 2, gpio1: 3, gpio2: 4, gpio3: 5,
    gpio4: 6, gpio5: 7, gpio6: 8, gpio7: 9, gpio8: 11, gpio9: 12, gpio10: 13, gpio11: 14, gpio12: 15, gpio13: 16,
    gpio14: 17, gpio15: 18, gpio16: 27, gpio17: 28, gpio18: 29, gpio19: 30, gpio20: 31, gpio21: 32, gpio22: 34,
    gpio23: 35, gpio24: 36, gpio25: 37, gpio26: 38, gpio27: 39, gpio28: 40, gpio29: 41,
  },
) {
  port pwr: Power { voltage: 1.62V .. 3.63V }
  port dvdd: Net
  port vreg_vin: Net
  port vreg_vout: Net
  port usb_vdd: Net
  port adc_avdd: Net
  port xin: Net
  port xout: Net
  port testen: Net
  port run: Net
  port swclk: Net
  port swdio: Net
  port usb: DiffPair
  port qspi_ss: Net
  port qspi_sclk: Net
  port qspi_sd0: Net
  port qspi_sd1: Net
  port qspi_sd2: Net
  port qspi_sd3: Net
  port gpio0: Net can [SPI(0).miso, UART(0).tx, I2C(0).sda, Gpio]
  port gpio1: Net can [SPI(0).cs, UART(0).rx, I2C(0).scl, Gpio]
  port gpio2: Net can [SPI(0).sclk, UART(0).cts, I2C(1).sda, Gpio]
  port gpio3: Net can [SPI(0).mosi, UART(0).rts, I2C(1).scl, Gpio]
  port gpio4: Net can [SPI(0).miso, UART(1).tx, I2C(0).sda, Gpio]
  port gpio5: Net can [SPI(0).cs, UART(1).rx, I2C(0).scl, Gpio]
  port gpio6: Net can [SPI(0).sclk, UART(1).cts, I2C(1).sda, Gpio]
  port gpio7: Net can [SPI(0).mosi, UART(1).rts, I2C(1).scl, Gpio]
  port gpio8: Net can [SPI(1).miso, UART(1).tx, I2C(0).sda, Gpio]
  port gpio9: Net can [SPI(1).cs, UART(1).rx, I2C(0).scl, Gpio]
  port gpio10: Net can [SPI(1).sclk, UART(1).cts, I2C(1).sda, Gpio]
  port gpio11: Net can [SPI(1).mosi, UART(1).rts, I2C(1).scl, Gpio]
  port gpio12: Net can [SPI(1).miso, UART(0).tx, I2C(0).sda, Gpio]
  port gpio13: Net can [SPI(1).cs, UART(0).rx, I2C(0).scl, Gpio]
  port gpio14: Net can [SPI(1).sclk, UART(0).cts, I2C(1).sda, Gpio]
  port gpio15: Net can [SPI(1).mosi, UART(0).rts, I2C(1).scl, Gpio]
  port gpio16: Net can [SPI(0).miso, UART(0).tx, I2C(0).sda, Gpio]
  port gpio17: Net can [SPI(0).cs, UART(0).rx, I2C(0).scl, Gpio]
  port gpio18: Net can [SPI(0).sclk, UART(0).cts, I2C(1).sda, Gpio]
  port gpio19: Net can [SPI(0).mosi, UART(0).rts, I2C(1).scl, Gpio]
  port gpio20: Net can [SPI(0).miso, UART(1).tx, I2C(0).sda, Gpio]
  port gpio21: Net can [SPI(0).cs, UART(1).rx, I2C(0).scl, Gpio]
  port gpio22: Net can [SPI(0).sclk, UART(1).cts, I2C(1).sda, Gpio]
  port gpio23: Net can [SPI(0).mosi, UART(1).rts, I2C(1).scl, Gpio]
  port gpio24: Net can [SPI(1).miso, UART(1).tx, I2C(0).sda, Gpio]
  port gpio25: Net can [SPI(1).cs, UART(1).rx, I2C(0).scl, Gpio]
  port gpio26: Net can [SPI(1).sclk, UART(1).cts, I2C(1).sda, Gpio, Adc]
  port gpio27: Net can [SPI(1).mosi, UART(1).rts, I2C(1).scl, Gpio, Adc]
  port gpio28: Net can [SPI(1).miso, UART(0).tx, I2C(0).sda, Gpio, Adc]
  port gpio29: Net can [SPI(1).cs, UART(0).rx, I2C(0).scl, Gpio, Adc]

  require(pwr.vcc, voltage: -0.5V .. 3.63V, level: abs_max, because: "ds 5.5.3.1 table 643, IOVDD")
  require(pwr.vcc, voltage: 1.62V .. 3.63V, because: "ds 5.6 table 655, IOVDD")
  require(dvdd, voltage: Range { min: 1.05V, max: 1.16V, nominal: 1.1V }, because: "ds 5.6 table 655, DVDD")
  require(vreg_vin, voltage: 1.62V .. 3.63V, because: "ds 5.6 table 655, VREG_VIN")
  provide(vreg_vout, voltage: 1.1V ± 3%, current: <= 100mA, because: "ds 2.10, default output")
  require(usb_vdd, voltage: 3.135V .. 3.63V, because: "ds 5.6 table 655, USB_VDD")
  require(adc_avdd, voltage: 1.62V .. 3.63V, because: "ds 5.6 table 655, ADC_AVDD")

  draws(pwr.vcc, pwr.gnd, i_io)
  draws(dvdd, pwr.gnd, i_core)
  draws(usb_vdd, pwr.gnd, i_usb)
  // The datasheet states no quiescent current. At 1.63 V in it still gives 1.1 V + 3 % (table 193), so it needs no more than the rest.
  regulates(
    vreg_vin, vreg_vout, pwr.gnd, voltage: 1.1V ± 3%, quiescent: >= 0A, dropout: 0V .. 497mV, limit: 100mA,
  )
  blocks(xin, xout)

  /// Current into DVDD.
  out i_core: Current = Range { min: 0A, max: 16.6mA, nominal: 10.9mA } because "ds 5.7.2 table 658, demo Popcorn, typical and maximum average"
  /// Current into IOVDD without what the GPIOs drive.
  out i_io: Current = Range { min: 0A, max: 4.3mA, nominal: 1.2mA } because "ds 5.7.2 table 658, BOOTSEL mode with USB activity, typical and maximum average"
  /// Current into USB_VDD.
  out i_usb: Current = Range { min: 0A, max: 2mA, nominal: 1.4mA } because "ds 5.7.2 table 658, BOOTSEL mode with USB activity, typical and maximum average"
}

/// Winbond W25Q16JV: 16 Mbit QSPI NOR flash in SOIC-8 (150 mil), the usual boot flash of an RP2040.
/// `si`/`so`/`wp`/`hold` are IO0 to IO3 in quad mode. Datasheet revision H (2019-04-08); it recommends no
/// land pattern, so the IPC lands of the SOIC apply.
component W25q16jv(
  part: PartId = PartId {
    manufacturer: "Winbond",
    mpn: "W25Q16JVSNIQ",
    datasheet: "https://www.winbond.com/resource-files/w25q16jv%20spi%20revh%2004082019%20plus.pdf",
    source: Datasheet,
  },
  package: Package = Soic(8),
  symbol: Symbol = Box { right: [[cs, clk, si, so, wp, hold]], top: [[pwr.vcc]],
      bottom: [[pwr.gnd]] },
  pads: {Pin: PadId} = {cs: 1, so: 2, wp: 3, pwr.gnd: 4, si: 5, clk: 6, hold: 7, pwr.vcc: 8},
) {
  port pwr: Power { voltage: 2.7V .. 3.6V }
  port cs: Net
  port so: Net
  port wp: Net
  port si: Net
  port clk: Net
  port hold: Net

  require(pwr.vcc, voltage: -0.6V .. 4.6V, level: abs_max, because: "ds 10.1 absolute maximum ratings, VCC")
  require(pwr.vcc, voltage: 2.7V .. 3.6V, because: "ds 10.2 operating ranges, VCC (3.0 V up for 133 MHz)")
  draws(pwr.vcc, pwr.gnd, i_supply)

  /// Typical while it is read at 104 MHz; the most while it is programmed or erased.
  out i_supply: Current = Range { min: 0A, max: 25mA, nominal: 8mA } because "ds 10.4, ICC3 typical, ICC4 to ICC7 maximum"
}

// ---- sensors -------------------------------------------------------------------------------------------------

/// Texas Instruments TMP1075: an I2C temperature sensor (LM75 pinout) in SOIC-8. `a0` to `a2` set the
/// address, `alert` is an open-drain output (pull it up when used). Datasheet SBOS854F (June 2024); the
/// I2C bus allows up to 2.56 MHz in high-speed mode, the port claims fast mode only.
component Tmp1075(
  part: PartId = PartId {
    manufacturer: "Texas Instruments",
    mpn: "TMP1075DR",
    datasheet: "https://www.ti.com/lit/ds/symlink/tmp1075.pdf",
    source: Datasheet,
  },
  package: Package = Soic(8),
  /// ds D0008A example board layout: lands 1.55 x 0.6 mm, rows 5.4 mm apart.
  land: Land = Land { z: 6.95mm, g: 3.85mm, x: 0.6mm },
  pads: {Pin: PadId} = {i2c.sda: 1, i2c.scl: 2, alert: 3, pwr.gnd: 4, a2: 5, a1: 6, a0: 7, pwr.vcc: 8},
) {
  port pwr: Power { voltage: 1.7V .. 5.5V }
  port i2c: I2C { speed: <= 400kHz }
  port alert: Net
  port a0: Net
  port a1: Net
  port a2: Net

  require(pwr.vcc, voltage: <= 6.5V, level: abs_max, because: "ds 6.1 absolute maximum ratings, V+")
  require(pwr.vcc, voltage: 1.7V .. 5.5V, because: "ds 6.3 recommended operating conditions, TMP1075")
  require(i2c.sda, voltage: -0.3V .. 6.5V, level: abs_max, because: "ds 6.1 absolute maximum ratings, SDA")
  require(i2c.scl, voltage: -0.3V .. 6.5V, level: abs_max, because: "ds 6.1 absolute maximum ratings, SCL")
  draws(pwr.vcc, pwr.gnd, i_supply)

  /// Typical: the average at the default conversion rate. The most: while it converts.
  out i_supply: Current = Range { min: 0A, max: 85µA, nominal: 10µA } because "ds 6.5, supply current"
}

// ---- protection, connectors, discretes -------------------------------------------------------------------------

/// STMicroelectronics USBLC6-2SC6: two-line ESD protection for a USB 2.0 data pair, SOT-23-6. Each data
/// line passes through (pins 1 and 6, 3 and 4). Datasheet DS4260 Rev 7 (December 2021).
component Usblc62sc6(
  part: PartId = PartId {
    manufacturer: "STMicroelectronics",
    mpn: "USBLC6-2SC6",
    datasheet: "https://www.st.com/resource/en/datasheet/usblc6-2.pdf",
    source: Datasheet,
  },
  package: Package = Sot23(6),
  /// ds figure 19, SOT23-6L footprint recommendation: lands 1.2 x 0.6 mm, 3.5 mm across, 1.1 mm gap.
  land: Land = Land { z: 3.5mm, g: 1.1mm, x: 0.6mm },
  /// JLCPCB's library footprint (SOT-23-6_L2.9-W1.6-P0.95-LS2.8-BL, C7519) has pin 1 bottom left, a
  /// quarter turn clockwise from ours, not the half turn of the usual SOT-23 entry of the CPL table:
  /// checked pad by pad against the EasyEDA library.
  cpl_rotation: Int = 270,
  pads: {Pin: PadId} = {io1: [1, 6], gnd: 2, io2: [3, 4], vbus: 5},
  /// Each data line passes through the part.
  joined: {Pin: Bool} = {io1: true, io2: true},
) {
  port io1: Net
  port io2: Net
  port vbus: Net
  port gnd: Net

  require(vbus, voltage: <= 5.25V, because: "ds electrical characteristics, VRM")
  // Each line has a diode from ground and one to VBUS, and VBUS a Transil to ground (ds figure 1).
  rectifies(gnd, io1, forward: v_f, at: 10mA)
  rectifies(gnd, io2, forward: v_f, at: 10mA)
  rectifies(io1, vbus, forward: v_f, at: 10mA)
  rectifies(io2, vbus, forward: v_f, at: 10mA)
  rectifies(gnd, vbus, forward: v_f, at: 10mA, breakdown: >= 6V)
  draws(vbus, gnd, i_leak)

  /// Forward voltage of its diodes at 10 mA.
  out v_f: Voltage = <= 1.1V because "ds table 2, VF at IF = 10 mA, max"
  out i_leak: Current = Range { min: 0A, max: 150nA, nominal: 10nA } because "ds table 2, IRM at 5.25 V"

  /// Reverse stand-off voltage.
  out v_rwm: Voltage = 5.25V because "ds electrical characteristics, VRM"
}

/// GCT USB4105-GF-A: USB Type-C receptacle for USB 2.0, 16 contacts, top mount. Its footprint names its
/// pads after the pins, so it needs no pad map. Drawing USB4105 revision B4 (2023-12-18); the
/// `UsbC16` footprint follows its recommended PCB layout. The shell stakes are 0.95 mm long.
component Usb4105(
  symbol: Symbol = Box {
    right: [[pin[Dp1], pin[Dn1], pin[Dp2], pin[Dn2]], [pin[Cc1],
      pin[Cc2]], [pin[Sbu1], pin[Sbu2]]],
    top: [[pin[Vbus]]],
    bottom: [[pin[Gnd], pin[Shield]]],
  },
  part: PartId = PartId {
    manufacturer: "GCT",
    mpn: "USB4105-GF-A",
    datasheet: "https://gct.co/files/drawings/usb4105.pdf",
    source: Datasheet,
  },
  package: Package = UsbC16,
) {
  port pin: {UsbCPin: Net}
  contacts(pin)

  out i_rated: Current = 5A because "drawing, current rating, VBUS contacts collectively"
}

/// GCT USB4105-GF-A-060 (LCSC C3025063): the receptacle with shell stakes of 0.60 mm. Drawing USB4105 revision B4, sheet 1,
/// ordering grid: the ending is the length of the stakes, and all of them share the layout and the ratings.
component Usb4105Stake060 for Usb4105 = Usb4105 with {
  part: PartId {
    manufacturer: "GCT",
    mpn: "USB4105-GF-A-060",
    datasheet: "https://gct.co/files/drawings/usb4105.pdf",
    source: Datasheet,
  },
}

/// GCT USB4105-GF-A-120 (LCSC C5184243): the receptacle with shell stakes of 1.20 mm, by the same ordering grid.
component Usb4105Stake120 for Usb4105 = Usb4105 with {
  part: PartId {
    manufacturer: "GCT",
    mpn: "USB4105-GF-A-120",
    datasheet: "https://gct.co/files/drawings/usb4105.pdf",
    source: Datasheet,
  },
}

/// Lite-On LTST-C191KGKT: a green LED in 0603 (1.6 x 0.8 x 0.55 mm). Pad 1 is the cathode. Datasheet
/// DS22-2000-228 revision L (2026-04-08).
component LtstC191kgkt(
  symbol: Symbol = Led,
  part: PartId = PartId {
    manufacturer: "Lite-On",
    mpn: "LTST-C191KGKT",
    datasheet: "https://optoelectronics.liteon.com/upload/download/DS22-2000-228/LTST-C191KGKT.PDF",
    source: Datasheet,
  },
  package: Package = ChipCap(I0603),
  /// ds 6.2 recommended soldering pad: 0.8 x 0.8 mm, 2.3 mm across.
  land: Land = Land { z: 2.3mm, g: 0.7mm, x: 0.8mm },
  /// ds package dimensions: 0.55 mm high, thinner than the capacitor body of `ChipCap`.
  height: Length = 0.55mm,
  pads: {Pin: PadId} = {cathode: 1, anode: 2},
) through anode -> cathode {
  port anode: Net
  port cathode: Net

  rectifies(anode, cathode, forward: v_f, at: 20mA)

  /// Forward voltage at 20 mA.
  out v_f: Voltage = 1.9V .. 2.4V because "ds electro-optical characteristics, VF at 20 mA"
  out i_f_max: Current = 25mA because "ds absolute maximum ratings, DC forward current"
}

/// Abracon ABM8-12.000MHZ-B2-T: a 12 MHz crystal, 3.2 x 2.5 mm, 18 pF load, the clock of an RP2040.
/// Pads 2 and 4 are the lid, one pin `gnd`. Datasheet revised 2020-07-29: the part number codes operating
/// temperature `B` (-20 °C to +70 °C) and tolerance `2` (±20 ppm), standard load capacitance and ESR, and
/// the standard stability of ±50 ppm over temperature. `Crystal3225` uses its recommended land pattern.
component Abm8Crystal12mhz(
  symbol: Symbol = CrystalCase,
  part: PartId = PartId {
    manufacturer: "Abracon",
    mpn: "ABM8-12.000MHZ-B2-T",
    datasheet: "https://abracon.com/Resonators/abm8.pdf",
    source: Datasheet,
  },
  package: Package = Crystal3225,
  pads: {Pin: PadId} = {a: 1, gnd: [2, 4], b: 3},
) through a -> b {
  port a: Net
  port b: Net
  port gnd: Net
  blocks(a, b)
  blocks(a, gnd)

  out frequency: Frequency = 12MHz ± 20ppm because "ds part numbering, tolerance code 2 at 25 °C"
  /// Load capacitance the crystal is cut for.
  out c_load: Capacitance = 18pF because "ds electrical characteristics, CL standard"
  out esr: Resistance = <= 120Ω because "ds table 1, standard ESR 12 to 15.999 MHz"
}

// ---- discrete diodes -----------------------------------------------------------------------------------------
//
// A SOT-23 diode does not follow the path order of `std::passive` (anode on pad 1, cathode on pad 2): each
// part below states its pads.

/// Diodes Inc. ZHCS1000: a 40 V, 1 A Schottky rectifier in SOT-23, for reverse-polarity protection of a
/// supply up to the AP2112K's 600 mA. Cathode on pad 1, anode on pad 3; the datasheet labels no pin 2, it
/// stays unconnected. Datasheet DS33220 Rev. 5-2 (June 2022).
component Zhcs1000(
  symbol: Symbol = Schottky,
  part: PartId = PartId {
    manufacturer: "Diodes Incorporated",
    mpn: "ZHCS1000TA",
    datasheet: "https://www.diodes.com/assets/Datasheets/ZHCS1000.pdf",
    source: Datasheet,
  },
  package: Package = Sot23(3),
  /// ds "suggested pad layout, SOT23 (standard)": lands 0.9 x 0.8 mm, rows 2.0 mm apart, 2.9 mm across.
  land: Land = Land { z: 2.9mm, g: 1.1mm, x: 0.8mm },
  pads: {Pin: PadId} = {cathode: 1, anode: 3},
  unconnected: PadId = 2,
) through anode -> cathode {
  port anode: Net
  port cathode: Net

  rectifies(anode, cathode, forward: v_f, at: i_f, breakdown: >= v_rrm)

  /// Repetitive peak reverse voltage.
  out v_rrm: Voltage = 40V because "ds maximum ratings, VR continuous reverse voltage"
  /// Average forward current.
  out i_f: Current = 1A because "ds maximum ratings, IF continuous forward current"
  /// Forward voltage at `i_f`.
  out v_f: Voltage = <= 500mV because "ds electrical characteristics, VF at IF = 1 A, max"
  /// Forward voltage at 500 mA.
  out v_f_500ma: Voltage = <= 400mV because "ds electrical characteristics, VF at IF = 500 mA, max"
  out power_rated: Wattage = 500mW because "ds thermal characteristics, PD at TA = 25 °C"
}

/// onsemi BZX84C3V3LT1G: a 3.3 V, 250 mW Zener diode in SOT-23 (case 318, style 8). Anode on pad 1,
/// cathode on pad 3, pin 2 not connected. Datasheet BZX84C2V4LT1/D Rev. 24 (November 2026).
component Bzx84c3v3(
  symbol: Symbol = Zener,
  part: PartId = PartId {
    manufacturer: "onsemi",
    mpn: "BZX84C3V3LT1G",
    datasheet: "https://www.onsemi.com/download/data-sheet/pdf/bzx84c2v4lt1-d.pdf",
    source: Datasheet,
  },
  package: Package = Sot23(3),
  /// ds case 318 recommended mounting footprint: lands 0.95 x 0.56 mm, 2.90 mm across.
  land: Land = Land { z: 2.9mm, g: 1.0mm, x: 0.56mm },
  pads: {Pin: PadId} = {anode: 1, cathode: 3},
  unconnected: PadId = 2,
) through anode -> cathode {
  port anode: Net
  port cathode: Net

  rectifies(anode, cathode, breakdown: v_z)

  /// Zener voltage at 5 mA.
  out v_z: Voltage = Range { min: 3.1V, max: 3.5V, nominal: 3.3V } because "ds electrical characteristics, VZ1 at IZT1 = 5 mA"
  out power_rated: Wattage = 250mW because "ds maximum ratings, PD on FR-5 board at 25 °C"
  /// Reverse leakage at 1 V.
  out i_r: Current = <= 5µA because "ds electrical characteristics, IR at VR = 1 V"
}

/// STMicroelectronics ESDA6V1L: two unidirectional Transil cells in SOT-23 with a common anode on pad 3
/// and the cathodes on pads 1 and 2; used as one TVS for a 5 V rail with both cells in parallel. Datasheet
/// "ESDAxxL" DocID7058 Rev 5 (July 2017).
component Esda6v1l(
  symbol: Symbol = Tvs,
  part: PartId = PartId {
    manufacturer: "STMicroelectronics",
    mpn: "ESDA6V1L",
    datasheet: "https://www.st.com/resource/en/datasheet/cd00002057.pdf",
    source: Datasheet,
  },
  package: Package = Sot23(3),
  /// ds figure 8, SOT23-3L recommended footprint: lands 0.95 x 0.48 mm, 2.89 mm across, 0.99 mm gap.
  land: Land = Land { z: 2.89mm, g: 0.99mm, x: 0.48mm },
  pads: {Pin: PadId} = {cathode: [1, 2], anode: 3},
) through anode -> cathode {
  port anode: Net
  port cathode: Net

  require(cathode, voltage: <= 5.25V, because: "ds table 2, VRM")
  rectifies(anode, cathode, breakdown: v_br)

  /// Reverse stand-off voltage.
  out v_rwm: Voltage = 5.25V because "ds table 2, VRM"
  /// Breakdown voltage at 1 mA.
  out v_br: Voltage = 6.1V .. 7.2V because "ds table 2, VBR at IR = 1 mA"
  /// Peak pulse current of one cell, 8/20 µs.
  out i_pp: Current = 18A because "ds table 1, Ipp (8/20 µs)"
  out p_pp: Wattage = 300W because "ds table 1, Ppp (8/20 µs)"
}

// ---- magnetics -----------------------------------------------------------------------------------------------

/// Murata BLM18KG601SN1D: a 600 Ω (100 MHz) chip ferrite bead in 0603 for a DC supply line, 1.3 A.
/// Reference specification JENF243A-0003AC-01 (read from LCSC's copy).
component Blm18kg601(
  symbol: Symbol = Ferrite,
  part: PartId = PartId {
    manufacturer: "Murata",
    mpn: "BLM18KG601SN1D",
    datasheet: "https://www.lcsc.com/datasheet/lcsc_datasheet_2304140030_Murata-Electronics-BLM18KG601SN1D_C85833.pdf",
    source: Datasheet,
  },
  package: Package = Chip(I0603),
  /// ds 10-1 standard land dimensions, BLM18K, reflow: gap 0.7 mm, width 0.7 mm, 1.8 to 2.0 mm across.
  land: Land = Land { z: 1.9mm, g: 0.7mm, x: 0.7mm },
  pads: {Pin: PadId} = {a: 1, b: 2},
) {
  port a: Net
  port b: Net

  resists(a, b, dcr)

  out z_100mhz: Resistance = 600Ω ± 25% because "ds 3 rating, impedance at 100 MHz"
  /// Rated current at 85 °C; 1.0 A at 125 °C.
  out i_rated: Current = 1.3A because "ds 3 rating, rated current at 85 °C"
  out dcr: Resistance = <= 0.15Ω because "ds 3 rating, DC resistance, initial"
}

/// Sunlord SDFL2012S100KTF: a 10 µH multilayer ferrite chip inductor in 0805 (2.0 x 1.25 x 0.85 mm) for
/// small currents, such as an LC filter on an analog supply. The catalog (revised 2025-05-23, read from
/// LCSC's copy) gives no land pattern; the IPC lands of the 0805 apply.
component Sdfl2012s100k(
  symbol: Symbol = Inductor,
  part: PartId = PartId {
    manufacturer: "Sunlord",
    mpn: "SDFL2012S100KTF",
    datasheet: "https://www.lcsc.com/datasheet/lcsc_datasheet_2310301641_Sunlord-SDFL2012S100KTF_C1046.pdf",
    source: Datasheet,
  },
  package: Package = ChipCap(I0805),
  pads: {Pin: PadId} = {a: 1, b: 2},
) {
  port a: Net
  port b: Net

  induces(a, b, inductance: value, series: dcr)

  out value: Inductance = 10µH ± 10% because "ds product identification, tolerance code K; specifications SDFL2012S100"
  out i_rated: Current = 15mA because "ds specifications SDFL2012S100, max. rated current"
  out dcr: Resistance = <= 1.15Ω because "ds specifications SDFL2012S100, max. DC resistance"
  /// Self-resonant frequency.
  out f_srf: Frequency = >= 24MHz because "ds specifications SDFL2012S100, min. self-resonant frequency"
}
