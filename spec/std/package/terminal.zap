/// Connectors that wires go into: screw terminals and headers for crimped plugs.

use std::units::*
use std::geometry::*
use std::layout::*
use std::mech::*
use std::package::{Density, Style}
use std::package::ipc::*
use std::package::drawing::*

/// A screw terminal of `n` poles at 5.08 mm: Kangnex WJ500V-5.08-xxP, drawing version A of 2024-03-10. Holes 1.5 mm, body
/// n x 5.08 mm wide and 10 mm deep, 4.5 mm of it behind the pins, 14.07 mm high. The wires come from below (-y). The drawing
/// gives no pad: the `land` is ours, with a ring of 0.6 mm. A smaller one leaves more room between two poles.
package ScrewTerminalPackage(
  n: Int, land: Length = 2.7mm, density: Density = Nominal, style: Style = Style {},
) -> [layout, body] {
  let pitch = 5.08mm
  let pads: [Pad; n] = pad(
    "{index + 1}", shape: if index == 0 then rect(land, land) else circle(land),
    at: ((index - (n - 1) / 2) * pitch, 0mm), layers: through, drill: 1.5mm,
  )
  let half = n * pitch / 2
  let housing = body(cuboid((-half, -5.5mm, 0mm), (half, 4.5mm, 14.07mm)), material: Plastic)
  let pins: [Body; n] = body(
    cuboid(
      (pads[index].at[0] - 0.45mm, -0.4mm, -4.2mm), (pads[index].at[0] + 0.45mm, 0.4mm, 0mm),
    ),
    material: Metal,
  )
  let seen = rect(2 * half, 10mm, at: (0mm, -0.5mm))
  footprint("TerminalBlock_WJ500V-5.08-{n}P")
  yard(pads, seen, courtyard_excess(density))
  assembled(seen)
  silkscreen(pads, seen, style: style)
}

/// A shrouded header of `n` contacts at 2 mm that lies on the board and is plugged from the side: JST PH, "SM4 type, side
/// entry", with the PC board layout of the catalog. The plug comes from below (-y), contact 1 is at the left. The pads `M1`
/// and `M2` hold the housing.
package JstPhSidePackage(n: Int, density: Density = Nominal, style: Style = Style {}) -> [layout, body] {
  let pitch = 2mm
  let reach = (n - 1) * pitch / 2
  // The end face of the wafer is at y = -4.5 mm; the lands of the contacts are 5.5 to 9 mm behind it.
  let contacts: [Pad; n] = pad("{index + 1}", shape: rect(1mm, 3.5mm), at: (index * pitch - reach, 2.75mm))
  let mounts = [
    pad("M1", shape: rect(1.5mm, 3.4mm), at: (-reach - 2.35mm, -2.6mm)),
    pad("M2", shape: rect(1.5mm, 3.4mm), at: (reach + 2.35mm, -2.6mm)),
  ]
  // 7.9 mm wide for two contacts, 7.6 mm deep, 5.5 mm high.
  let half = reach + 2.95mm
  let housing = body(cuboid((-half, -4.5mm, 0mm), (half, 3.1mm, 5.5mm)), material: Plastic)
  mating_face(at: (0mm, -4.5mm, 2.75mm), tilt: (90deg, 0deg))
  let seen = rect(2 * half, 7.6mm, at: (0mm, -0.7mm))
  footprint("JST_PH_S{n}B-PH-SM4-TB")
  yard(contacts + mounts, seen, courtyard_excess(density))
  assembled(seen)
  silkscreen(contacts + mounts, seen, pin1: true, style: style)
}
