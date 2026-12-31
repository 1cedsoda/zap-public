// --- case: ok
// The sensor node: USB 5 V in through a ferrite, ESD protection, TVS and
// reverse-polarity diode, LDO to 3.3 V, an RP2040 with its boot flash and 12 MHz crystal, an I2C temperature
// sensor, an LED bar, a filtered analog supply, a clamped analog input, a UART and a USB data pair to the outside.
use std::units::*
use std::electrical::*
use std::design::*
use std::build::*
use std::production::*
use std::i18n::text
use std::iface::{Power, I2C, UART, DiffPair}
use std::passive::{Resistor, Capacitor}
use std::connector::{UsbCPin, PinHeader}
use std::package::*
use std::mech::MountingHole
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
  let j_usb = Usb4105() { //~ info drc.hole_clearance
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
  let fb = Blm18kg601() { a: usb.vcc, b: vbus }
  let tvs = Esda6v1l() { cathode: vbus, anode: gnd }
  let d_rev = Zhcs1000() { anode: vbus, cathode: vin }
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
  let mcu = Rp2040() { //~ warning assembly.spacing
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
  let l_a = Sdfl2012s100k() { a: v3, b: avcc }
  purpose(l_a, Filter(avcc))
  let c_a = Capacitor(value: 1µF ± 10%, v_rated: >= 6.3V, dielectric: X5R, package: ChipCap(I0603)) { a: avcc, b: gnd }
  purpose(c_a, Filter(avcc))

  // 12 MHz crystal (18 pF load) with its load capacitors.
  let y1 = Abm8Crystal12mhz() { a: mcu.xin, b: mcu.xout, gnd: gnd }
  let c_x1 = Capacitor(value: 27pF ± 5%, dielectric: C0G, package: ChipCap(I0402)) { a: mcu.xin, b: gnd }
  let c_x2 = Capacitor(value: 27pF ± 5%, dielectric: C0G, package: ChipCap(I0402)) { a: mcu.xout, b: gnd }

  // An analog input from outside, through a series resistor and clamped by a Zener, on ADC0.
  let r_in = Resistor(value: 1kΩ ± 1%, package: Chip(I0603)) { a: sense, b: mcu.gpio26 }
  let z_in = Bzx84c3v3() { cathode: mcu.gpio26, anode: gnd }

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

  // Rules
  c_out.v_bias = 3.3V
  rail.current_max = ldo.i_out_max
  assert supply.voltage >= rail.voltage + ldo.v_dropout
  assert c_out.c_eff >= 0.5µF
}
context Default {
  root: Main()
  quantity: 10
  stages: [fab(Jlcpcb), smt(Jlcpcb, side: top, parts: all - [j_uart]), hand(InHouse, parts: [j_uart])]
}
// --- file: case.pcb.zap
// The board: a rectangle around every part (the mounting holes included) with rounded corners.
board_outline(fits(all, margin: 1mm), radius: 2mm)

// USB comes in at the left edge; power flows to the right into the MCU and the sensor.
place(j_usb, at: (5mm, 20mm), rot: 270deg)
place(r_cc1, at: (11mm, 29mm))
place(r_cc2, at: (11mm, 11mm))
place(esd, at: (12mm, 20mm), rot: 90deg)
place(fb, at: (15.5mm, 25mm))
place(tvs, at: (16mm, 20.5mm))
place(d_rev, at: (16mm, 16mm))
place(c_bulk, at: (17mm, 11mm), rot: 90deg)
place(ldo, at: (24mm, 20mm))
place(c_in, at: (20.5mm, 19.5mm), rot: 90deg)
place(c_out, at: (27.5mm, 19.5mm), rot: 90deg)
place(mcu, at: (37mm, 20mm), rot: 90deg)
place(c_core, at: (31mm, 24mm), rot: 90deg)
place(flash, at: (25mm, 30mm))
place(y1, at: (37mm, 12mm))
place(l_a, at: (31mm, 27mm))
place(c_a, at: (31mm, 29.5mm))
place(r_in, at: (44mm, 15mm), rot: 90deg)
place(z_in, at: (47mm, 15mm))
place(sensor, at: (51mm, 22mm))
place(r_sda, at: (46mm, 26.5mm), locked: true)
place(bar, at: (34mm, 33mm))
place(j_uart, at: (50mm, 33mm), rot: 90deg)
place(hole, at: [(1mm, 4mm), (58mm, 4mm), (1mm, 37mm), (58mm, 37mm)])

// Decoupling at the MCU pin it serves, the crystal's load capacitors at the crystal's pads.
place(c_mcu, rot: 90deg)
near(c_mcu, mcu.pwr.vcc, max: 2.5mm)
place(c_x1, rot: 90deg)
near(c_x1, y1.a, max: 2mm)
place(c_x2, rot: 90deg)
near(c_x2, y1.b, max: 2mm)

// The I2C pull-ups in a row, 2 mm apart, starting at the locked `r_sda`.
align([r_sda, r_scl], shape: column, pitch: 2mm)

// Ground pours on both sides, constructed from these lines every time the board is built.
let gnd_top = zone(gnd, on: top, clearance: 0.3mm, connect: thermal(spoke: 0.3mm, gap: 0.25mm))
let gnd_bottom = zone(gnd, on: bottom, clearance: 0.3mm, connect: thermal(spoke: 0.3mm, gap: 0.25mm))

// USB data as one pair: straight out of the ESD array and the MCU (the nodes move with the parts), routed as one
// bundle in between.
let usb_dp = track([esd.io1, mcu.usb.p], width: 0.2mm, clearance: 0.15mm, path: [
  node(id: "e", at: rel(esd.io1, (-1.6mm, 0mm))), auto(), node(id: "m", at: rel(mcu.usb.p, (0mm, 1.6mm))),
])
let usb_dn = track([esd.io2, mcu.usb.n], width: 0.2mm, clearance: 0.15mm, path: [
  node(id: "e", at: rel(esd.io2, (-1.6mm, 0mm))), auto(), node(id: "m", at: rel(mcu.usb.n, (0mm, 1.6mm))),
])
bundle([usb_dp, usb_dn], spacing: 0.2mm)
let usb_dp_in = track([j_usb.pin[Dp1], esd.io1], width: 0.2mm, clearance: 0.15mm)
let usb_dn_in = track([j_usb.pin[Dn1], esd.io2], width: 0.2mm, clearance: 0.15mm)

// Power, 0.5 mm wide: the receptacle through the bead, the diode and the bulk capacitor into the LDO.
let vbus_in_track = track([j_usb.pin[Vbus], esd.vbus, fb.a], width: 0.5mm)
let vbus_track = track([fb.b, tvs.cathode, d_rev.anode], width: 0.5mm)
let vin_track = track([d_rev.cathode, c_bulk.a, c_in.a, ldo.vin], width: 0.5mm)

// Everything else is left to the router; the 3.3 V rail is wider.
route(all, width: 0.2mm, clearance: 0.15mm)
route(v3, width: 0.4mm, clearance: 0.15mm)
// --- file: case.sch.zap
// Where the main parts go, which helpers sit by which pin, how labels look. The rest is arranged automatically.
place(j_usb, at: (20mm, 185mm))
near(esd, j_usb.pin[Dn2])
near(r_cc1, j_usb.pin[Cc1])
near(r_cc2, j_usb.pin[Cc2])
place(fb, at: (60mm, 215mm))
near(tvs, fb.b)
place(d_rev, at: (90mm, 215mm))
near(c_bulk, d_rev.cathode)
place(ldo, at: (125mm, 220mm))
near(c_in, ldo.vin)
near(c_out, ldo.vout)
place(mcu, at: (150mm, 170mm))
place(flash, at: (95mm, 110mm))
place(y1, at: (104.14mm, 154.94mm))
place(c_x1, at: (99.06mm, 142.24mm))
place(c_x2, at: (114.3mm, 142.24mm))
near(c_core, mcu.dvdd)
near(l_a, mcu.adc_avdd)
near(c_a, l_a.b)
place(j_uart, at: (255mm, 180mm))
place(sensor, at: (235mm, 150mm))
place(r_sda, at: (213.36mm, 165.1mm))
place(r_scl, at: (203.2mm, 165.1mm))
place(bar, at: (229.87mm, 129.54mm), mirror: true)
place(r_in, at: (230mm, 93.98mm), rot: 180deg)
near(z_in, r_in.b)

label(boot, style: input)
label(status, style: output)
label(io, style: bidir)
expand(bar)
// --- file: led_bar.zap
use std::units::*
use std::electrical::Net
use std::i18n::text
use std::iface::Power
use std::package::*
use std::passive::Resistor
use std::parts::LtstC191kgkt

/// `n` LEDs, each through a series resistor sized from the rail voltage and the LED's forward voltage.
module LedBar(
  n: Int = 4,
  /// The LED current every part combination must give. The LTST-C191KGKT's VF spread (1.9 to 2.4 V) on a
  /// 3.3 V rail lets one resistor value hold the current to about ± 27 % at best: ± 20 % has no solution
  /// (`field.empty` on `r.value`).
  i_led: Current = 5mA ± 30%,
) title text("LED bar", zh: "LED 指示灯条") {
  port rail: Power
  port data: [Net; n]

  let led: [LtstC191kgkt; n] = LtstC191kgkt() { cathode: rail.gnd }
  // The resistor must give a current within `i_led` for every rail voltage and forward voltage the parts
  // allow: the highest current at the highest rail and lowest VF, the lowest at the opposite.
  let r: [Resistor; n] = Resistor(
    value: (rail.voltage.max - led[index].v_f.min) / i_led.max .. (rail.voltage.min - led[index].v_f.max) / i_led.min,
    package: Chip(I0402),
  ) { a: data, b: led[index].anode }

  assert n * i_led <= rail.current_max

  out i_total: Current = n * i_led
}
// --- file: led_bar.pcb.zap
// A row of LEDs with their resistors below, 3 mm apart, one pattern point per element.
place(led, at: axis(n: n, pitch: 3mm), rot: 90deg)
place(r, at: axis(n: n, pitch: 3mm, origin: (0mm, -2.5mm)), rot: 90deg)
