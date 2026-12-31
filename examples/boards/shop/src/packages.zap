/// Land patterns that `std::package` does not have, each from the drawing it names.

use std::units::*
use std::geometry::*
use std::layout::*
use std::mech::*
use std::package::{Density, Style}
use std::package::ipc::*
use std::package::drawing::*

/// A tact switch with four gullwing terminals: XKB TS-1187A, drawing A0, "PCB layout, top view" (lands 1.0 x 0.75 mm, 7.0 mm
/// across, 4.5 mm high). Pads 1 and 2 (terminals A and B) are one contact, 3 and 4 (C and D) the other.
package TactSwitch(height: Length, density: Density = Nominal, style: Style = Style {}) -> [layout, body] {
  let pads: [Pad; 4] = pad(
    "{index + 1}", shape: rect(1mm, 0.75mm),
    at: (if index == 0 or index == 2 then -3mm else 3mm, if index < 2 then 1.875mm else -1.875mm),
  )
  let housing = body(cuboid((-2.55mm, -2.55mm, 0mm), (2.55mm, 2.55mm, 1.2mm)), material: Metal)
  let key = body(cylinder(d: 2mm, height: height - 1.2mm), material: Metal, at: (0mm, 0mm, 1.2mm))
  let seen = rect(5.1mm, 5.1mm)
  footprint("SW_XKB_TS-1187A")
  yard(pads, seen, courtyard_excess(density))
  assembled(seen)
  silkscreen(pads, seen, style: style)
}
/// SOT-89 with five leads. The datasheet of the PT4115 (Rev EN_2.9, "SOT89-5 package") gives the part and no lands: these reach
/// 0.35 mm beyond the leads and 0.25 mm behind them. The metal under the part belongs to pin 2 and is pad 6.
package Sot89x5(density: Density = Nominal, style: Style = Style {}) -> [layout, body] {
  let row = 1.65mm
  let below: [Pad; 3] = pad("{index + 1}", shape: rect(0.6mm, 1.6mm), at: ((index - 1) * 1.5mm, -row))
  let above: [Pad; 2] = pad("{index + 4}", shape: rect(0.6mm, 1.6mm), at: ((1 - 2 * index) * 1.5mm, row))
  let slug = pad("6", shape: rect(1.7mm, 2.7mm), at: (0mm, 0.5mm))
  let core = body(cuboid((-2.25mm, -1.25mm, 0mm), (2.25mm, 1.25mm, 1.5mm)), material: Epoxy)
  let seen = rect(4.5mm, 2.5mm)
  footprint("SOT-89-5")
  yard(below + above + [slug], seen, courtyard_excess(density))
  assembled(seen, pin1: true)
  silkscreen(below + above + [slug], seen, pin1: true, style: style)
}
