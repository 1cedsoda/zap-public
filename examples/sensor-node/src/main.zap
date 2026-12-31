// The sensor node: USB 5 V in through a ferrite, ESD protection, TVS and
// reverse-polarity diode, LDO to 3.3 V, an RP2040 with its boot flash and 12 MHz crystal, an I2C temperature
// sensor, an LED bar, a filtered analog supply, a clamped analog input, a UART and a USB data pair to the outside.
// What it is made with is in `contexts.zap`.
use std::units::*
use std::electrical::*
use std::design::*
use std::i18n::text
use std::iface::{Power, I2C, UART, DiffPair}
use std::passive::{Resistor, Capacitor}
use std::connector::{UsbCPin, PinHeader}
use std::package::*
use std::mech::MountingHole
use std::model::draws
use std::test::*
use std::parts::{
  Ap2112k33, Rp2040, W25q16jv, Tmp1075, Usblc62sc6, Usb4105, Abm8Crystal12mhz, Zhcs1000, Bzx84c3v3, Esda6v1l,
  Blm18kg601, Sdfl2012s100k
}
use ./led_bar::LedBar

board Main() title text("Sensor node", zh: "传感器节点") {
  // Interface
  port usb: Power { voltage: 5V ± 5% }
  port uart: UART
  port usb_d: DiffPair
  port sense: Net

  // Nets
  net vbus
  net vin
  net v3 is Supply
  net avcc
  net vcore
  net gnd is Return { usb.gnd }
  net boot
  net status title text("Status LED", zh: "状态指示") { mcu.gpio25 }
  net io { mcu.gpio15 }
  net cc1
  net cc2

  // Content
  // The receptacle: both data pairs joined, CC pulled down (a sink), the shield on ground.
  let j_usb = Usb4105() {
    pin[Vbus]: usb.vcc, pin[Gnd]: gnd, pin[Shield]: gnd,
    pin[Dp1]: usb_d.p, pin[Dp2]: usb_d.p, pin[Dn1]: usb_d.n, pin[Dn2]: usb_d.n,
    pin[Cc1]: cc1, pin[Cc2]: cc2,
    _: nc,
  }
  let r_cc1 = Resistor(value: 5.1kΩ ± 1%, package: Chip(I0402)) { a: cc1, b: gnd }
  purpose(r_cc1, PullDown(cc1))
  let r_cc2 = Resistor(value: 5.1kΩ ± 1%, package: Chip(I0402)) { a: cc2, b: gnd }
  purpose(r_cc2, PullDown(cc2))
  let esd = Usblc62sc6() { io1: usb_d.p, io2: usb_d.n, vbus: usb.vcc, gnd: gnd }

  // Input protection: bead, clamp, reverse-polarity diode, bulk capacitor. USB 2.0 allows at most 10 µF on
  // VBUS at attach, and a ceramic avoids derating a tantalum at 5.25 V.
  let fb = Blm18kg601()
  let tvs = Esda6v1l() { cathode: vbus, anode: gnd }
  let d_rev = Zhcs1000()
  let c_bulk = Capacitor(value: 10µF ± 20%, v_rated: >= 10V, dielectric: X5R, package: ChipCap(I0805)) { a: vin, b: gnd }
  purpose(c_bulk, Bulk(vin))

  let supply = Power { vcc: vin, gnd: gnd, voltage: 4.4V .. 5.25V }
  let rail = Power { vcc: v3, gnd: gnd }

  // A CMOS LDO, always on, with its input and output capacitors. The output capacitor keeps enough of its
  // capacitance at 3.3 V of DC bias (`c_eff`, std::passive::Capacitor).
  let ldo = Ap2112k33() { vin: vin, vout: v3, gnd: gnd, en: vin }
  let c_in = Capacitor(value: 1µF ± 10%, v_rated: >= 10V, dielectric: X7R, package: ChipCap(I0805)) { a: vin, b: gnd }
  let c_out = Capacitor(value: 1µF ± 10%, v_rated: >= 10V, dielectric: X7R, package: ChipCap(I0805)) { a: v3, b: gnd }

  // The MCU: IO and the regulator input on 3.3 V, its core on the internal regulator's 1.1 V, the boot
  // flash on the QSPI pins (`boot` is its chip select, pulled low for the USB boot loader).
  let mcu = Rp2040() {
    pwr: rail, usb: usb_d,
    vreg_vin: v3, usb_vdd: v3, vreg_vout: vcore, dvdd: vcore, adc_avdd: avcc,
    testen: gnd, qspi_ss: boot,
    gpio0: uart.tx, gpio1: uart.rx,
    _: nc,
  }
  let c_mcu = Capacitor(value: 100nF ± 10%, v_rated: >= 6.3V, dielectric: X7R, package: ChipCap(I0402)) { a: v3, b: gnd }
  purpose(c_mcu, Decoupling(mcu.pwr.vcc))
  let c_core = Capacitor(value: 1µF ± 10%, v_rated: >= 6.3V, dielectric: X5R, package: ChipCap(I0402)) { a: vcore, b: gnd }
  let flash = W25q16jv() {
    pwr: rail, cs: boot, clk: mcu.qspi_sclk,
    si: mcu.qspi_sd0, so: mcu.qspi_sd1, wp: mcu.qspi_sd2, hold: mcu.qspi_sd3,
  }

  // Analog supply through an LC filter.
  let l_a = Sdfl2012s100k()
  purpose(l_a, Filter(avcc))
  let c_a = Capacitor(value: 1µF ± 10%, v_rated: >= 6.3V, dielectric: X5R, package: ChipCap(I0603))
  purpose(c_a, Filter(avcc))

  // 12 MHz crystal (18 pF load) with its load capacitors.
  let y1 = Abm8Crystal12mhz() { a: mcu.xin, b: mcu.xout, gnd: gnd }
  let c_x1 = Capacitor(value: 27pF ± 5%, dielectric: C0G, package: ChipCap(I0402)) { a: mcu.xin, b: gnd }
  let c_x2 = Capacitor(value: 27pF ± 5%, dielectric: C0G, package: ChipCap(I0402)) { a: mcu.xout, b: gnd }

  // An analog input from outside, through a series resistor and clamped by a Zener, on ADC0.
  let r_in = Resistor(value: 1kΩ ± 1%, package: Chip(I0603))
  let z_in = Bzx84c3v3()

  // The temperature sensor on I2C0 (GPIO4 SDA, GPIO5 SCL) at address 0x48 (A0 to A2 low).
  let bus = I2C { sda: mcu.gpio4, scl: mcu.gpio5, speed: 100kHz }
  note(bus, "100 kHz is enough for one sensor; 400 kHz possible")
  let I2C { sda, scl, .. } = bus
  let sensor = Tmp1075() { pwr: rail, i2c: bus, a0: gnd, a1: gnd, a2: gnd, alert: nc }
  let r_sda = Resistor(value: 4.7kΩ ± 5%, package: Chip(I0402)) { a: v3, b: sda }
  purpose(r_sda, PullUp(sda))
  let r_scl = Resistor(value: 4.7kΩ ± 5%, package: Chip(I0402)) { a: v3, b: scl }
  purpose(r_scl, PullUp(scl))

  // The UART on a 1x4 header: ground, the MCU's TX and RX, 3.3 V. Through-hole and generic: soldered by hand.
  let j_uart = PinHeader(n: 4, i_rated: 1A) { pin: [gnd, uart.tx, uart.rx, v3] }

  // Four M3 holes for the enclosure.
  let hole: [MountingHole; 4] = MountingHole()
  let bar = LedBar(n: 4) { rail: rail, data: [mcu.gpio16, mcu.gpio17, mcu.gpio18, mcu.gpio19] }

  // What is drawn besides what the parts state: this board offers 100 mA at the header; the MCU's pins drive the LEDs
  // from its IO supply; its ADC takes about 150 µA, which varies (Raspberry Pi Pico datasheet, 4.3; that of the RP2040 has
  // no figure), so six times that is allowed for.
  draws(j_uart.pin[3], j_uart.pin[0], 0A .. 100mA)
  draws(mcu.pwr.vcc, gnd, 0A .. bar.i_total.max)
  draws(mcu.adc_avdd, mcu.pwr.gnd, Range { min: 0A, max: 1mA, nominal: 150µA })

  // Wiring
  connect usb.vcc -> fb -> vbus -> d_rev -> vin
  connect v3 -> l_a -> avcc -> c_a -> gnd
  connect sense -> r_in -> mcu.gpio26 -> (z_in.cathode, z_in.anode) -> gnd

  // Rules
  c_out.v_bias = 3.3V
  rail.current_max = ldo.i_out_max
  assert supply.voltage >= rail.voltage + ldo.v_dropout
  assert c_out.c_eff >= 0.5µF
}

/// The rail after the plug. The host switches VBUS on in 0.5 ms or more. Every part takes what its datasheet says from the
/// first volts on. Of the regulator that is bought only typical values are known, 320 mV and 10 µA: the test holds if no
/// part is worse than what it assumes here.
test Startup(rise: Time = [500µs, 2ms]) for Main {
  ldo.v_dropout in <= 640mV because "assumed: twice the typical value, at a sixth of the current it is stated for"
  ldo.i_q in <= 100µA because "assumed: ten times the typical value"
  let r = transient(stop: 6ms, step: 5µs, supply: [ramp(usb.vcc, from: 0V, to: 5V ± 5%, in: rise)])
  assert r.v(v3).reaches(3.135V .. 3.6V, by: 3ms) because "the USB of the RP2040 needs 3.135 V, 3 ms after the plug"
  assert worst_case(r.v(v3).level(at: 3ms)) >= 3.135V because "the parts are not at their nominal values"
  assert worst_case(r.v(v3).max) <= 3.6V because "the flash takes 3.6 V at most"
}
