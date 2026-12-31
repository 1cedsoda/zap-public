/// Aluminum electrolytic capacitors in a can on a square base.

use std::units::*
use std::geometry::*
use std::layout::*
use std::mech::*
use std::package::{Density, Style}
use std::package::ipc::*
use std::package::drawing::*

/// An aluminum capacitor in a can on a square base, the positive pin as pad 1 at the left. `base` is the side of the base
/// (`A`, `B`), `gap` the space between the terminals (`P`), `terminal` their length (`E`) and `lead` their width (`W`).
/// The maker recommends no lands: they are those IPC-7351 computes for terminations of these sizes.
package AluminumCanPackage(
  diameter: Length, height: Length, base: Length, gap: Length, terminal: Length, lead: Length,
  density: Density = Nominal, style: Style = Style {},
) -> [layout, body] {
  let l = computed_land(middle(gap) + 2 * middle(terminal) ± 0.2mm, terminal, lead, goals_of(Chip, density))
  let plus = pad("1", shape: rounded(land_length(l), l.x), at: (-land_center(l), 0mm))
  let minus = pad("2", shape: rounded(land_length(l), l.x), at: (land_center(l), 0mm))
  let seat = body(cuboid((-base / 2, -base / 2, 0mm), (base / 2, base / 2, 1mm)), material: Plastic)
  let barrel = body(cylinder(d: diameter, height: height - 1mm), material: Metal, at: (0mm, 0mm, 1mm))

  let seen = rect(base, base)
  footprint("CP_Elec_{diameter / 1mm}x{height / 1mm}mm")
  yard([plus, minus], seen, courtyard_excess(density))
  assembled(seen, pin1: true)
  silkscreen([plus, minus], seen, pin1: true, style: style)
}
