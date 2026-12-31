// --- case: ldo
// The block states what it needs and gives: the rail gets its voltage from the regulator.
use std::units::*
use std::electrical::*
use std::iface::Power
use std::active::Ldo

module Main() {
  port usb: Power
  port v3: Power
  connect usb.gnd, v3.gnd
  usb.voltage = 5V ± 5%
  let ldo = Ldo(v_out: 3.3V ± 1%, i_out_max: 500mA, v_in_max: 6V, v_dropout: <= 400mV) { input: usb, output: v3 }
  assert v3.voltage in 3.2V .. 3.4V
}

// --- case: ldo_without_headroom
use std::units::*
use std::electrical::*
use std::iface::Power
use std::active::Ldo

module Main() {
  port input: Power
  port output: Power
  connect input.gnd, output.gnd
  input.voltage = 3.4V
  let ldo = Ldo(v_out: 3.3V, i_out_max: 100mA, v_in_max: 6V, v_dropout: 400mV) { input: input, output: output } //~ error assert.failed
}

// --- case: buck
// The two resistors of the divider are open until selection chooses them for the output.
use std::units::*
use std::electrical::*
use std::iface::Power
use std::active::Buck

module Main() {
  port v12: Power
  port v5: Power
  connect v12.gnd, v5.gnd
  v12.voltage = 12V ± 10%
  let buck = Buck( //~ warning assert.undecided
    v_out: 5V ± 4%, i_out_max: 2A, v_in_max: 18V, f_sw: 500kHz, v_fb: 0.8V ± 1.5%, inductance: 10µH,
  ) {
    input: v12, output: v5,
  }
  assert v5.voltage in 4.8V .. 5.2V
}

// --- case: amplifiers
use std::units::*
use std::electrical::*
use std::active::{Opamp, OpampMulti, Comparator}

module Main() {
  port v: Net is Supply
  port gnd: Net is Return
  port sig: [Net; 2]
  port buffered: [Net; 2]
  port level: Net
  let one = Opamp() { in_p: level, in_n: level, out: nc, v_pos: v, v_neg: gnd }
  let dual = OpampMulti(n: 2) { v_pos: v, v_neg: gnd }
  connect dual.ch.in_p, sig
  connect dual.ch.in_n, buffered
  connect dual.ch.out, buffered
  let trip = Comparator(open_drain: true) { in_p: buffered[0], in_n: level, out: nc, v_pos: v, v_neg: gnd }
}

// --- case: jtag
use std::electrical::Net
use std::iface::Jtag

component Target() { port jtag: Jtag }
module Main() {
  port debug: Jtag
  let u = Target() { jtag: debug }
}
