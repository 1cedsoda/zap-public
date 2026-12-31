/// Texas Instruments DRV8871 as this board uses it.

use std::units::*
use std::electrical::*
use std::package::{Package, PadId}
use std::parts::PartId
use std::symbol::Symbol

/// TI DRV8871: an H-bridge for one brushed motor, 6.5 V to 45 V, 3.6 A peak, with a current limit set by a resistor.
/// SO PowerPAD-8. Datasheet SLVSCY9B (revised July 2016).
component Drv8871(
  part: PartId = PartId {
    manufacturer: "Texas Instruments",
    mpn: "DRV8871DDAR",
    datasheet: "https://www.ti.com/lit/ds/symlink/drv8871.pdf",
    source: Datasheet,
  },
  package: Package = SoicEp8 {},
  symbol: Symbol = Box { left: [[in1, in2], [ilim]], right: [[out1, out2]], top: [[vm]], bottom: [[gnd]] },
  /// GND 1, PGND 7 and the pad under the part all go to the board's ground.
  pads: {Pin: PadId} = {gnd: [1, 7, 9], in2: 2, in1: 3, ilim: 4, vm: 5, out1: 6, out2: 8},
) {
  port vm: Net is Supply
  port gnd: Net is Return
  port in1: Net is Input
  port in2: Net is Input
  port ilim: Net
  port out1: Net
  port out2: Net

  require(vm, voltage: -0.3V .. 50V, level: abs_max, because: "ds 6.1 absolute maximum ratings, VM")
  require(vm, voltage: 6.5V .. 45V, because: "ds 6.3 recommended operating conditions, VM")
  require([in1, in2], voltage: -0.3V .. 7V, level: abs_max, because: "ds 6.1 absolute maximum ratings, logic input voltage")
  require([in1, in2], voltage: 0V .. 5.5V, because: "ds 6.3 recommended operating conditions, VI")

  /// The trip current is this over the resistor at `ilim`, which is 15 kΩ at least.
  out k_trip: Voltage = Range { min: 59kV, max: 69kV, nominal: 64kV } because "ds 6.5, VILIM"
  out i_peak: Current = 3.6A because "ds 6.3, peak output current"
}
