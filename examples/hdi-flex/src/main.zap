// A temperature probe: an RP2040 on a dense rigid board, its sensor at the end of a flexible tail that is bent once when
// the probe is assembled. The board owns its stackups; a context selects one.
use std::units::*
use std::electrical::*
use std::design::*
use std::layers::*
use std::iface::{Power, I2C, UART}
use std::passive::{Resistor, Capacitor}
use std::connector::PinHeader
use std::model::draws
use std::package::*
use std::parts::{Ap2112k33, Rp2040, W25q16jv, Tmp1075, Abm8Crystal12mhz}

/// The stackups this board supports.
enum MainStack { RigidFlex, Rigid }

board Main(stack: MainStack = RigidFlex) {
  let main_stack = match stack { RigidFlex => RigidFlex6(), Rigid => Hdi6() }

  // Interface
  port supply: Power { voltage: 5V ± 5% }
  port uart: UART

  // Nets
  net v3 is Supply
  net vcore
  net gnd is Return { supply.gnd }
  net boot

  // Content
  let rail = Power { vcc: v3, gnd: gnd }
  let j_main = PinHeader(n: 4, i_rated: 1A) { pin: [supply.vcc, gnd, uart.tx, uart.rx] }
  let ldo = Ap2112k33() { vin: supply.vcc, vout: v3, gnd: gnd, en: supply.vcc }
  let c_in = Capacitor(value: 1µF ± 10%, v_rated: >= 10V, dielectric: X7R, package: ChipCap(I0805)) { a: supply.vcc, b: gnd }
  let c_out = Capacitor(value: 1µF ± 10%, v_rated: >= 10V, dielectric: X7R, package: ChipCap(I0805)) { a: v3, b: gnd }

  let mcu = Rp2040() {
    pwr: rail,
    vreg_vin: v3, usb_vdd: v3, vreg_vout: vcore, dvdd: vcore, adc_avdd: v3,
    testen: gnd, qspi_ss: boot,
    gpio0: uart.tx, gpio1: uart.rx,
    _: nc,
  }
  let c_mcu: [Capacitor; 4] = Capacitor(value: 100nF ± 10%, v_rated: >= 6.3V, dielectric: X7R, package: ChipCap(I0402)) { a: v3, b: gnd }
  let c_core = Capacitor(value: 1µF ± 10%, v_rated: >= 6.3V, dielectric: X5R, package: ChipCap(I0402)) { a: vcore, b: gnd }
  let flash = W25q16jv() {
    pwr: rail, cs: boot, clk: mcu.qspi_sclk,
    si: mcu.qspi_sd0, so: mcu.qspi_sd1, wp: mcu.qspi_sd2, hold: mcu.qspi_sd3,
  }
  let y1 = Abm8Crystal12mhz() { a: mcu.xin, b: mcu.xout, gnd: gnd }
  let c_x1 = Capacitor(value: 27pF ± 5%, dielectric: C0G, package: ChipCap(I0402)) { a: mcu.xin, b: gnd }
  let c_x2 = Capacitor(value: 27pF ± 5%, dielectric: C0G, package: ChipCap(I0402)) { a: mcu.xout, b: gnd }

  // The sensor on the tail, at I2C address 0x48, with its capacitor beside it.
  let bus = I2C { sda: mcu.gpio4, scl: mcu.gpio5, speed: 100kHz }
  let I2C { sda, scl, .. } = bus
  let sensor = Tmp1075() { pwr: rail, i2c: bus, a0: gnd, a1: gnd, a2: gnd, alert: nc }
  let c_sensor = Capacitor(value: 100nF ± 10%, v_rated: >= 6.3V, dielectric: X7R, package: ChipCap(I0402)) { a: v3, b: gnd }
  purpose(c_sensor, Decoupling(sensor.pwr.vcc))
  let r_sda = Resistor(value: 4.7kΩ ± 5%, package: Chip(I0402)) { a: v3, b: sda }
  purpose(r_sda, PullUp(sda))
  let r_scl = Resistor(value: 4.7kΩ ± 5%, package: Chip(I0402)) { a: v3, b: scl }
  purpose(r_scl, PullUp(scl))

  // About 150 µA, which varies from chip to chip (Raspberry Pi Pico datasheet, 4.3; that of the RP2040 has no figure), so
  // six times that is allowed for.
  draws(mcu.adc_avdd, mcu.pwr.gnd, Range { min: 0A, max: 1mA, nominal: 150µA })

  // Rules
  c_out.v_bias = 3.3V
  rail.current_max = ldo.i_out_max
}
