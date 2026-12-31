// --- case: fixed
// The smallest whole project: a circuit, its layout and its schematic.
use std::units::*
use std::electrical::Net
use std::passive::Resistor

board Main() {
  port vin: Net
  port vout: Net
  port gnd: Net

  let r_top = Resistor(value: 10kΩ ± 1%) { a: vin, b: vout }
  let r_bottom = Resistor(value: 10kΩ ± 1%) { a: vout, b: gnd }

  assert r_bottom.value / (r_top.value + r_bottom.value) in 0.48 .. 0.52
}
context Default {
  root: Main()
}
// --- file: case.pcb.zap
place(r_top, at: (0mm, 0mm))
place(r_bottom, at: (10mm, 0mm))
board_outline(fits(all, margin: 1mm))
route(all, width: 0.25mm)
// --- file: case.sch.zap
place(r_top, at: (20mm, 40mm), rot: 270deg)
place(r_bottom, at: (20mm, 15mm), rot: 270deg)
label(gnd, style: ground)

// --- case: open
// A reusable divider: the relation narrows one resistor from the other and the ratio.
use std::units::*
use std::electrical::Net
use std::passive::Resistor

module Divider(ratio: Ratio, r_low: Resistance = 10kΩ ± 1%) {
  port top: Net
  port out_: Net
  port bot: Net
  let r_hi = Resistor() { a: top, b: out_ }
  let r_lo = Resistor(value: r_low) { a: out_, b: bot }
  r_hi.value = r_lo.value * (1 / ratio - 1)
  out r_total: Resistance = r_hi.value + r_lo.value
}
module Main() {
  port vin: Net
  port vfb: Net
  port gnd: Net
  let fb = Divider(ratio: 0.25) { top: vin, out_: vfb, bot: gnd }
  assert fb.r_total in 39kΩ .. 41kΩ
}

// --- case: sized_as_a_whole
// Std has the circuit, selection chooses its parts together; until then its asserts are open.
use std::units::*
use std::electrical::*
use std::passive::{Divider, RcFilter}

module Main() {
  port v5: Net
  port adc: Net
  port gnd: Net
  let sense = Divider(v_in: 5V, v_out: 3.3V ± 1%, current: 50µA .. 500µA) { bot: gnd } //~ warning assert.undecided
  let filter = RcFilter(cutoff: 1.6kHz ± 25%) { gnd: gnd } //~ warning assert.undecided
  connect v5 -> sense -> filter -> adc
  assert sense.i_total <= 6mA //~ warning assert.undecided
}

// --- case: ratio_wrong
use std::units::*
use std::electrical::Net
use std::passive::Resistor

module Main() {
  port vin: Net
  port vout: Net
  port gnd: Net
  let r_top = Resistor(value: 10kΩ ± 1%) { a: vin, b: vout }
  let r_bottom = Resistor(value: 20kΩ ± 1%) { a: vout, b: gnd }
  assert r_bottom.value / (r_top.value + r_bottom.value) in 0.48 .. 0.52 //~ error assert.failed
}
