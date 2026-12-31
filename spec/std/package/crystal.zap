/// Crystals in ceramic packages.

use std::units::*
use std::geometry::*
use std::layout::*
use std::mech::*
use std::package::{Density, Style}
use std::package::ipc::*
use std::package::drawing::*

/// 3.2 mm x 2.5 mm with four pads (Abracon ABM8, Epson FA-238, NDK NX3225): 1 and 3 are the crystal, 2 and 4 the lid,
/// counter-clockwise from the lower left. The lands are those Abracon recommends for the ABM8 (revised 07-29-20: 1.3 x
/// 1.05 mm, gaps 1.0 mm and 0.7 mm).
package Crystal3225Package(density: Density = Nominal, style: Style = Style {}) -> [layout, body] {
  let corners = [(-1.15mm, -0.875mm), (1.15mm, -0.875mm), (1.15mm, 0.875mm), (-1.15mm, 0.875mm)]
  let pads: [Pad; 4] = pad("{index + 1}", shape: rounded(1.3mm, 1.05mm), at: corners[index])
  let base = body(cuboid((-1.6mm, -1.25mm, 0mm), (1.6mm, 1.25mm, 0.6mm)), material: Ceramic)
  let lid = body(cuboid((-1.45mm, -1.1mm, 0.6mm), (1.45mm, 1.1mm, 0.75mm)), material: Metal)

  let seen = rect(3.2mm, 2.5mm)
  footprint("Crystal_SMD_3225-4Pin_{suffix(density)}")
  yard(pads, seen, courtyard_excess(density))
  assembled(seen)
  silkscreen(pads, seen, style: style)
}

  /// Any other one by its dimensions: two pads at the ends, or four at the corners, counter-clockwise from the lower left.
  package CrystalPackage(
    pins: Int, length: Length, width: Length, height: Length,
    /// The lands and how far their centres are from the middle.
    land_length: Length, land_width: Length, x: Length, y: Length = 0mm,
    density: Density = Nominal, style: Style = Style {},
  ) -> [layout, body] {
    assert pins == 2 or pins == 4 because "a crystal has 2 or 4 pads"
    let corners = if pins == 4 then [(-x, -y), (x, -y), (x, y), (-x, y)] else [(-x, 0mm), (x, 0mm)]
    let pads: [Pad; corners.len] = pad("{index + 1}", shape: rounded(land_length, land_width), at: corners[index])
    let core = body(cuboid((-length / 2, -width / 2, 0mm), (length / 2, width / 2, height)), material: Ceramic)
    let seen = rect(length, width)
    footprint("Crystal_SMD-{pins}Pin_{length / 1mm}x{width / 1mm}mm_{suffix(density)}")
    yard(pads, seen, courtyard_excess(density))
    assembled(seen)
    silkscreen(pads, seen, style: style)
  }
