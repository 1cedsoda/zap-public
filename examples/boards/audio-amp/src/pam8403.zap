/// Diodes Incorporated PAM8403 as this board uses it.

use std::units::*
use std::electrical::*
use std::package::{Package, PadId, Land}
use std::parts::PartId
use std::symbol::Symbol

/// One bridge output, which drives a speaker between its two pins.
interface Bridge {
  net p
  net n
}

/// PAM8403: a filterless stereo class-D amplifier, 3 W into 4 Ω from 5 V, in SO-16. Datasheet DS36439 Rev. 2-3 (September
/// 2020), which marks it "not recommended for new design" in favor of the PAM8406.
component Pam8403(
  part: PartId = PartId {
    manufacturer: "Diodes Incorporated",
    mpn: "PAM8403DR-H",
    datasheet: "https://www.diodes.com/assets/Datasheets/PAM8403.pdf",
    source: Datasheet,
  },
  package: Package = Soic(16),
  /// ds "suggested pad layout": Y1 6.40, Y 1.45, X 0.67 mm.
  land: Land = Land { z: 6.4mm, g: 3.5mm, x: 0.67mm },
  symbol: Symbol = Box {
    left: [[in_l, in_r], [vref], [mute, shdn]], right: [[left.p, left.n], [right.p, right.n]], top: [[vdd, pvdd]],
    bottom: [[gnd, pgnd]],
  },
  pads: {Pin: PadId} = {
    left.p: 1, pgnd: [2, 15], left.n: 3, pvdd: [4, 13], mute: 5, vdd: 6, in_l: 7, vref: 8, in_r: 10, gnd: 11, shdn: 12,
    right.n: 14, right.p: 16,
  },
  unconnected: PadId = 9,
) {
  port vdd: Net is Supply
  port pvdd: Net is Supply
  port gnd: Net is Return
  port pgnd: Net is Return
  port in_l: Net
  port in_r: Net
  port vref: Net
  /// Low mutes; pulled up inside.
  port mute: Net
  /// Low shuts down; pulled up inside.
  port shdn: Net
  port left: Bridge
  port right: Bridge

  require([vdd, pvdd], voltage: <= 6V, level: abs_max, because: "ds absolute maximum ratings, supply voltage")
  require([vdd, pvdd], voltage: 2.5V .. 5.5V, because: "ds recommended operating conditions")

  /// The feedback resistor inside; the gain is `2 * r_f / r_i`.
  out r_f: Resistance = 142kΩ because "ds application information, maximum gain"
  out r_i_min: Resistance = 18kΩ because "ds application information, maximum gain"
}
