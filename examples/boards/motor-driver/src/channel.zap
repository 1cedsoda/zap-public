/// One motor: the bridge, its capacitors, the resistor of the current limit and the terminal of the motor.
use std::units::*
use std::electrical::*
use std::design::*
use std::passive::{Resistor, Capacitor}
use std::package::*
use shop::parts::{Wj500v, Rvt1v101}
use ./drv8871::Drv8871

module Channel() {
  port vm: Net
  port gnd: Net
  port in1: Net
  port in2: Net

  net out1
  net out2

  let u = Drv8871() { vm: vm, gnd: gnd, in1: in1, in2: in2, out1: out1, out2: out2 }
  // 2.1 A, the example of the datasheet (8.2.1).
  let r_ilim = Resistor(value: 30kΩ ± 1%, package: Chip(I0603)) { a: u.ilim, b: gnd }
  let c_vm = Capacitor(value: 100nF ± 10%, v_rated: >= 50V, dielectric: X7R, package: ChipCap(I0603)) { a: vm, b: gnd }
  purpose(c_vm, Decoupling(u.vm))
  let c_bulk = Rvt1v101() { pos: vm, neg: gnd }
  purpose(c_bulk, Bulk(vm))
  let j_motor = Wj500v() { pin: [out1, out2] }

  /// The current at which the bridge chops.
  out i_limit: Current = u.k_trip / r_ilim.value
  assert r_ilim.value >= 15kΩ because "ds 7.3.3, the smallest resistor allowed"
  assert i_limit <= u.i_peak
  assert i_limit <= j_motor.i_rated
}
