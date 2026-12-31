/// A land pattern for parts with straight leads.

use std::units::*
use std::geometry::*
use std::layout::*
use std::mech::*
use std::package::{Density, Style}
use std::package::ipc::*
use std::package::drawing::*

/// A box of `width` x `length` x `height` with leads at `leads`, numbered from 1. The drawings give the holes; the lands are
/// ours.
package LeadedBox(
  name: String, leads: [Point], drill: Length, land: Length, width: Length, length: Length, height: Length,
  density: Density = Nominal, style: Style = Style {},
) -> [layout, body] {
  let pads: [Pad; leads.len] = pad("{index + 1}", shape: circle(land), at: leads[index], layers: through, drill: drill)
  let core = body(cuboid((-width / 2, -length / 2, 0mm), (width / 2, length / 2, height)), material: Plastic)
  let seen = rect(width, length)
  footprint(name)
  yard(pads, seen, courtyard_excess(density))
  assembled(seen)
  silkscreen(pads, seen, style: style)
}
