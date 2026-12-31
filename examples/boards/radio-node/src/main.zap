// A LoRa stick for USB: an RP2040 with flash and crystal, a radio module, and a line of 50 Ω to the socket of the antenna, on
// four layers.
use std::units::*
use std::electrical::*
use std::design::*
use std::iface::{Power, DiffPair}
use std::passive::{Resistor, Capacitor}
use std::connector::{PinHeader, UsbCPin}
use std::package::*
use std::mech::MountingHole
use std::parts::{Ap2112k33, Rp2040, W25q16jv, Usblc62sc6, Usb4105, Abm8Crystal12mhz, LtstC191kgkt}
use shop::parts::Ts1187
use ./ra01sh::{Ra01sh, Ufl}

board Main() {
  net vbus is Supply { voltage: 5V ± 5% }
  net v3 is Supply
  net gnd is Return
  net vcore
  net boot
  /// Between the connector and the resistors, and from there to the controller.
  net plug_p
  net plug_n
  net dp
  net dn

  let j_usb = Usb4105() {
    pin[Vbus]: vbus, pin[Gnd]: gnd, pin[Shield]: gnd,
    pin[Dp1]: plug_p, pin[Dp2]: plug_p, pin[Dn1]: plug_n, pin[Dn2]: plug_n,
    _: nc,
  }
  let r_cc: [Resistor; 2] = Resistor(value: 5.1kΩ ± 1%, package: Chip(I0402)) { a: [j_usb.pin[Cc1], j_usb.pin[Cc2]], b: gnd }
  gen { for i in 0..2 { purpose(r_cc[i], PullDown(r_cc[i].a)) } }
  let esd = Usblc62sc6() { io1: plug_p, io2: plug_n, vbus: vbus, gnd: gnd }
  let r_usb: [Resistor; 2] = Resistor(value: 27Ω ± 1%, package: Chip(I0402)) { a: [plug_p, plug_n], b: [dp, dn] }

  let ldo = Ap2112k33() { vin: vbus, vout: v3, gnd: gnd, en: vbus }
  let c_in = Capacitor(value: 1µF ± 10%, v_rated: >= 16V, dielectric: X7R, package: ChipCap(I0603)) { a: vbus, b: gnd }
  let c_out = Capacitor(value: 10µF ± 10%, v_rated: >= 10V, dielectric: X5R, package: ChipCap(I0805)) { a: v3, b: gnd }
  let rail = Power { vcc: v3, gnd: gnd }

  let mcu = Rp2040() {
    pwr: rail, usb: DiffPair { p: dp, n: dn },
    vreg_vin: v3, usb_vdd: v3, adc_avdd: v3, vreg_vout: vcore, dvdd: vcore, testen: gnd, qspi_ss: boot,
    _: nc,
  }
  // One for each pin of the 3.3 V, one for each pin of the core, 1 µF at both ends of the regulator (ds 2.9.7 and 2.10).
  let c_mcu: [Capacitor; 8] = Capacitor(value: 100nF ± 10%, v_rated: >= 16V, dielectric: X7R, package: ChipCap(I0402)) {
    a: v3, b: gnd,
  }
  let c_dvdd: [Capacitor; 2] = Capacitor(value: 100nF ± 10%, v_rated: >= 16V, dielectric: X7R, package: ChipCap(I0402)) {
    a: vcore, b: gnd,
  }
  let c_reg = Capacitor(value: 1µF ± 10%, v_rated: >= 6.3V, dielectric: X5R, package: ChipCap(I0402)) { a: v3, b: gnd }
  let c_core = Capacitor(value: 1µF ± 10%, v_rated: >= 6.3V, dielectric: X5R, package: ChipCap(I0402)) { a: vcore, b: gnd }

  let flash = W25q16jv() {
    pwr: rail, cs: boot, clk: mcu.qspi_sclk,
    si: mcu.qspi_sd0, so: mcu.qspi_sd1, wp: mcu.qspi_sd2, hold: mcu.qspi_sd3,
  }
  let c_flash = Capacitor(value: 100nF ± 10%, v_rated: >= 16V, dielectric: X7R, package: ChipCap(I0402)) { a: v3, b: gnd }
  purpose(c_flash, Decoupling(flash.pwr.vcc))
  // Held while the plug goes in, the button starts the loader over USB.
  let r_boot = Resistor(value: 1kΩ ± 1%, package: Chip(I0402)) { a: boot }
  let s_boot = Ts1187() { a: r_boot.b, b: gnd }

  // 27 pF in series with 27 pF and some 4 pF of the board are the 18 pF of the crystal. 1 kΩ holds its drive down.
  let y = Abm8Crystal12mhz() { a: mcu.xin, gnd: gnd }
  let r_y = Resistor(value: 1kΩ ± 1%, package: Chip(I0402)) { a: mcu.xout, b: y.b }
  let c_y: [Capacitor; 2] = Capacitor(value: 27pF ± 5%, v_rated: >= 16V, dielectric: C0G, package: ChipCap(I0402)) {
    a: [y.a, y.b], b: gnd,
  }

  let radio = Ra01sh() {
    pwr: rail, miso: mcu.gpio16, nss: mcu.gpio17, sck: mcu.gpio18, mosi: mcu.gpio19,
    reset: mcu.gpio20, busy: mcu.gpio21, dio1: mcu.gpio22, txen: mcu.gpio23, rxen: mcu.gpio24,
    dio2: nc, dio3: nc,
  }
  let c_radio = Capacitor(value: 100nF ± 10%, v_rated: >= 16V, dielectric: X7R, package: ChipCap(I0402)) { a: v3, b: gnd }
  purpose(c_radio, Decoupling(radio.pwr.vcc))
  let c_burst = Capacitor(value: 10µF ± 10%, v_rated: >= 10V, dielectric: X5R, package: ChipCap(I0805)) { a: v3, b: gnd }
  purpose(c_burst, Bulk(radio.pwr.vcc))
  // The place of a matching network, 0 Ω as in the datasheet.
  let r_ant = Resistor(value: 0Ω, package: Chip(I0402)) { a: radio.ant }
  let j_ant = Ufl() { sig: r_ant.b, shell: gnd }

  let led = LtstC191kgkt() { cathode: gnd }
  let r_led = Resistor(value: 1kΩ ± 1%, package: Chip(I0402)) { a: mcu.gpio25, b: led.anode }
  let j_debug = PinHeader(n: 3, i_rated: 1A) { pin: [mcu.swclk, gnd, mcu.swdio] }
  let hole: [MountingHole; 4] = MountingHole()

  // 100 mA for the controller and its flash beside the radio.
  assert ldo.i_out_max >= radio.i_supply + 100mA
}
