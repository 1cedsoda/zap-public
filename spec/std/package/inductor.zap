/// Inductors with a body of their own; the small ones are chips.

use std::units::*
use std::geometry::*
use std::layout::*
use std::mech::*
use std::package::{Density, Style}
use std::package::ipc::*
use std::package::drawing::*

/// A square power inductor with two lands of `length` x `width`, `gap` apart.
package PowerInductorPackage(
  side: Length, height: Length, gap: Length, length: Length, width: Length, density: Density = Nominal, style: Style = Style {},
) -> [layout, body] {
  let center = (gap + length) / 2
  let pads: [Pad; 2] = pad("{index + 1}", shape: rect(length, width), at: ((2 * index - 1) * center, 0mm))
  let core = body(cuboid((-side / 2, -side / 2, 0mm), (side / 2, side / 2, height)), material: Epoxy)
  let seen = rect(side, side)
  footprint("L_{side / 1mm}x{side / 1mm}mm")
  yard(pads, seen, courtyard_excess(density))
  assembled(seen)
  silkscreen(pads, seen, style: style)
}
