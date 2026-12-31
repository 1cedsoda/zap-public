// --- case: literals
// Every unit and prefix of `std::units`, in Unicode and ASCII. Bounds keep slack where a scale is not exact.
use std::units::*

module Main() {
  assert 4.7µF == 4.7uF
  assert 4.7μF == 4.7uF
  assert 10kΩ == 10kOhm
  assert 10kΩ == 10kOhm
  assert 1mS * 1kΩ == 1.0
  assert 90° in 1.57rad .. 1.58rad
  assert 90deg == 90°
  assert 25% == 0.25
  assert 50ppm == 0.005%
  assert 1000ppb == 1ppm
  assert 25°C == 298.15K

  assert 1inch == 1000mil
  assert 1inch == 25.4mm
  assert 1cm == 10mm
  assert 1mm * 1mm == 1mm2
  assert 1kg == 1000g
  assert 1h == 60min
  assert 1min == 60s
  assert 1fs * 1000 == 1ps
  assert 1TΩ == 1000GΩ

  assert 1V * 1A == 1W
  assert 1W * 1h == 1Wh
  assert 1kWh == 3.6MJ
  assert 2.2Ah == 7920C
  assert 500mAh == 1800C
  assert 1µF * 1V == 1µC
  assert 1mH * 1A / 1ms == 1V
  assert 1Wb / 1m2 == 1T
  assert 1mT == 1000µT
  assert 1N * 1m == 1Nm
  assert 1Nm == 1J
  assert 1kPa * 1m2 == 1kN
  assert 115.2kbps == 115.2kHz
  assert 1mmol * 1000 == 1mol
  assert 20mcd * 50 == 1cd
}

// --- case: dimensions
// Dimensions as types; those with the same vector are one type (`Torque` and `Energy`, `DataRate` and `Frequency`).
use std::units::*

module Main() {
  let p: Wattage = 3.3V * 100mA
  let slew: SlewRate = 10V / 1µs
  let rth: ThermalResistance = 40K / 1W
  let tc: TemperatureCoefficient = 50ppm / 1K
  let z: Impedance = 50Ω ± 10%
  let r: Resistance = z
  let rate: DataRate = 1MHz
  let t: Torque = 2Nm
  let e: Energy = t

  assert p == 330mW
  assert slew * 2µs == 20V
  assert rth * 0.5W == 20K
  assert tc * 20K == 0.1%
  assert r <= 55Ω
  assert rate == 1Mbps
  assert e == 2J
}

// --- case: passives
// The parts of `std::passive` beside each other: an LED states its forward voltage by its color, the resistor follows
// from the rail and the LED.
use std::units::*
use std::electrical::*
use std::iface::Power
use std::passive::{Resistor, Capacitor, PolarizedCapacitor, Led, Diode, Crystal, TestPoint}

module Main() {
  port rail: Power { voltage: 3.3V ± 5% }
  port xin: Net
  port xout: Net
  net mid
  net led_a
  net vprot

  let r_hi = Resistor(value: 10kΩ ± 1%, power_rated: >= 63mW) { a: rail.vcc, b: mid }
  let r_lo = Resistor(value: 10kΩ ± 1%) { a: mid, b: rail.gnd }
  let c_mid = Capacitor(value: 100nF ± 10%, v_rated: >= 10V, dielectric: X7R) { a: mid, b: rail.gnd }
  let tp = TestPoint() { p: mid }

  let led = Led(color: Amber, i_f: 2mA ± 10%) { anode: led_a, cathode: rail.gnd }
  let r_led = Resistor() { a: rail.vcc, b: led_a }
  r_led.value = (rail.voltage - led.v_f) / led.i_f

  let d = Diode(kind: Schottky, v_rrm: >= 20V) { anode: rail.vcc, cathode: vprot }
  let c_bulk = PolarizedCapacitor(value: >= 47µF, v_rated: >= 6.3V) { pos: vprot, neg: rail.gnd }

  let y1 = Crystal(frequency: 8MHz, tolerance: <= 20ppm, c_load: 12pF) { a: xin, b: xout }
  let c_x1 = Capacitor(value: 18pF ± 5%, dielectric: C0G) { a: xin, b: rail.gnd }
  let c_x2 = Capacitor(value: 18pF ± 5%, dielectric: C0G) { a: xout, b: rail.gnd }

  assert r_lo.value / (r_hi.value + r_lo.value) in 0.48 .. 0.52
  assert led.v_f in 1.8V .. 2.4V
  assert r_led.value in 300Ω .. 900Ω
}

// --- case: led_color
// A blue LED does not have the forward voltage of a red one.
use std::units::*
use std::electrical::*
use std::passive::Led

module Main() {
  port a: Net
  port k: Net
  let led = Led(color: Blue) { anode: a, cathode: k }
  assert led.v_f in 1.8V .. 2.2V //~ error assert.failed
}

// --- case: buses
// A bus with a parameter, whose field each end narrows, and a UART crossed member by member.
use std::units::*
use std::electrical::*
use std::iface::{SPI, UART}

component Flash() { port spi: SPI { speed: <= 104MHz } }
component Gps() { port uart: UART }
component Mcu() {
  port spi: SPI { speed: <= 50MHz }
  port uart: UART
}
module Main() {
  let bus = SPI { speed: 20MHz }
  let mcu = Mcu() { spi: bus }
  let flash = Flash() { spi: bus }
  let gps = Gps()
  connect mcu.uart.tx, gps.uart.rx
  connect mcu.uart.rx, gps.uart.tx
  mcu.uart.baud = gps.uart.baud
  gps.uart.baud = 9600bps

  assert flash.spi.speed == 20MHz
  assert mcu.uart.baud == 9.6kbps
}

// --- case: usb2
// An interface in an interface (`USB2.d`, `USB2.vbus`) at a connector with the names of its pins as keys.
use std::units::*
use std::electrical::*
use std::iface::USB2
use std::passive::Resistor
use std::connector::{UsbC2, UsbCPin}

component Mcu() { port usb: USB2 }
module Main() {
  net gnd is Return
  let mcu = Mcu()
  let j = UsbC2(i_rated: >= 3A) {
    pin[Vbus]: mcu.usb.vbus.vcc, pin[Gnd]: gnd, pin[Shield]: gnd,
    pin[Dp1]: mcu.usb.d.p, pin[Dp2]: mcu.usb.d.p, pin[Dn1]: mcu.usb.d.n, pin[Dn2]: mcu.usb.d.n,
    _: nc,
  }
  let r_cc1 = Resistor(value: 5.1kΩ ± 1%) { a: j.pin[Cc1], b: gnd }
  let r_cc2 = Resistor(value: 5.1kΩ ± 1%) { a: j.pin[Cc2], b: gnd }
  connect mcu.usb.vbus.gnd, gnd
  mcu.usb.vbus.voltage = 4.75V .. 5.25V
  mcu.usb.d.z_diff = 90Ω ± 10%

  assert mcu.usb.d.z_diff in 80Ω .. 100Ω
  assert mcu.usb.speed <= 480Mbps
}

// --- case: connectors
// Headers with a number of pins, and pinouts by name.
use std::units::*
use std::electrical::*
use std::iface::{Swd, UART}
use std::connector::*

component Mcu() {
  port swd: Swd
  port uart: UART
}
module Main() {
  port io: [Net; 4]
  port bus: [Net; 3]
  port mains: [Net; 2]
  port vcc: Net
  net gnd is Return

  let j1 = PinHeader(n: 4) { pin: io }
  let j2 = PinHeader2(n: 3, pitch: 1.27mm) { a: bus, b: bus }
  let j3 = TerminalBlock(n: 2, v_rated: >= 300V, i_rated: >= 10A) { pin: mains }
  let mcu = Mcu() {}
  let dbg = CortexDebug10() {
    pin[VTref]: vcc, pin[Swdio]: mcu.swd.swdio, pin[Swclk]: mcu.swd.swclk,
    pin[Gnd3]: gnd, pin[Gnd5]: gnd, pin[GndDetect]: gnd,
    _: nc,
  }
  let ser = SerialCable6() { pin[Gnd]: gnd, pin[Vcc]: vcc, pin[Txd]: mcu.uart.rx, pin[Rxd]: mcu.uart.tx, _: nc }

  assert j1.pitch == 2.54mm
  assert j2.pitch == 1.27mm
}

// --- case: unknown_pin
use std::electrical::*
use std::connector::CortexDebug10

module Main() {
  port a: Net
  let dbg = CortexDebug10() { pin[Swdi]: a, _: nc } //~ error name.unresolved
}

// --- case: fab_profiles
// The targets of `std::fab` are values, which a project copies with changes.
use std::units::*
use std::fab::*

module Main() {
  assert JlcpcbStandard2L.min_track == 0.1mm
  assert JlcpcbStandard4L.min_track < JlcpcbStandard2L.min_track
  assert OshparkStandard.min_edge_clearance == 0.381mm
  assert PcbwayStandard.copper_layers == 2
  assert JlcpcbStandard2L.track >= JlcpcbStandard2L.min_track
  let mine = FabProfile { ..JlcpcbStandard2L, min_track: 0.2mm }
  assert mine.min_track > JlcpcbStandard2L.min_track
}

// --- case: capacitance_under_bias
// A ceramic capacitor keeps `c_eff` at the voltage across it.
use std::units::*
use std::electrical::*
use std::iface::Power
use std::parts::Ap2112k33
use std::passive::Capacitor

module Main() {
  port vin: Power
  port v3: Power
  connect vin.gnd, v3.gnd
  vin.voltage = 4.5V .. 5.5V
  let u = Ap2112k33() { vin: vin.vcc, vout: v3.vcc, gnd: vin.gnd, en: vin.vcc }
  let c_out = Capacitor(value: 1µF ± 10%, v_rated: 10V) { a: v3.vcc, b: v3.gnd }
  c_out.bias_loss = 0.3 .. 0.6
  c_out.v_bias = v3.voltage

  assert v3.voltage in 3.2V .. 3.4V
  assert c_out.c_eff >= 0.7µF
  assert c_out.c_eff <= 1µF
}

// --- case: over_the_rating
// Seven volts are above what the regulator works at and above what it survives.
use std::units::*
use std::electrical::*
use std::iface::Power
use std::parts::Ap2112k33

module Main() {
  port vin: Power
  port v3: Power
  connect vin.gnd, v3.gnd
  vin.voltage = 7V
  let u = Ap2112k33() { vin: vin.vcc, vout: v3.vcc, gnd: vin.gnd, en: vin.vcc } //~ error erc.abs_max //~ error erc.range
}

// --- case: over_the_stand_off
// The clamp of a 5 V rail on 12 V.
use std::units::*
use std::electrical::*
use std::parts::Esda6v1l
use std::passive::Resistor

module Main() {
  net v12 is Supply { voltage: 12V }
  net gnd is Return
  let tvs = Esda6v1l() { cathode: v12, anode: gnd } //~ error erc.range
  let r = Resistor(value: 10kΩ ± 1%) { a: v12, b: gnd }
}

// --- case: converter
// The buck converter of `std::parts` inside its operating range, with its divider.
use std::units::*
use std::electrical::*
use std::iface::Power
use std::parts::Tps563201
use std::passive::{Resistor, Inductor, Capacitor}

module Main() {
  port vbus: Net is Supply { voltage: 4.75V .. 5.25V }
  port output: Power
  net gnd is Return { output.gnd }
  net sw
  net fb
  net bst
  let u = Tps563201() { vin: vbus, gnd: gnd, en: vbus, sw: sw, fb: fb, bst: bst }
  let c_bst = Capacitor(value: 100nF ± 10%) { a: bst, b: sw }
  let l1 = Inductor(value: 4.7µH ± 20%) { a: sw, b: output.vcc }
  let r_top = Resistor(value: 33kΩ ± 1%) { a: output.vcc, b: fb }
  let r_bot = Resistor(value: 10kΩ ± 1%) { a: fb, b: gnd }
}
