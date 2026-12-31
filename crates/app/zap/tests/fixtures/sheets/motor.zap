//! A motor driver on two supplies, controlled over a plug.
use std::units::*
use std::electrical::*
use std::design::*
use std::passive::{Resistor, Capacitor}
use std::connector::PinHeader
use std::parts::Ap2112k33

component Driver() {
  port in1: Net
  port in2: Net
  port sleep_in: Net
  port sense: Net
  port out1: Net
  port out2: Net
  port vm: Net
  port vcc: Net
  port gnd: Net
}

board Main() {
  net vm is Supply
  net v3 is Supply
  net gnd is Return
  net motor_a
  net motor_b

  let j_power = PinHeader(n: 2, i_rated: 3A) { pin: [gnd, vm] }
  let c_bulk = Capacitor(value: 100µF) { a: vm, b: gnd }
  let reg = Ap2112k33() { vin: vm, vout: v3, gnd: gnd, en: vm }
  let c1 = Capacitor(value: 1µF) { a: vm, b: gnd }
  let c2 = Capacitor(value: 1µF) { a: v3, b: gnd }
  let j_ctl = PinHeader(n: 4, i_rated: 1A) { pin: [gnd, drv.in1, drv.in2, drv.sleep_in] }
  let drv = Driver() { vm: vm, vcc: v3, gnd: gnd, out1: motor_a, out2: motor_b }
  let c3 = Capacitor(value: 100nF) { a: vm, b: gnd }
  let c4 = Capacitor(value: 100nF) { a: v3, b: gnd }
  let r_sleep = Resistor(value: 10kΩ) { a: v3, b: drv.sleep_in }
  let r_sense = Resistor(value: 100mΩ) { a: drv.sense, b: gnd }
  let j_motor = PinHeader(n: 2, i_rated: 3A) { pin: [motor_a, motor_b] }
}
