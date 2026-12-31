/// Straight through-hole pin headers.

use std::units::*
use std::geometry::*
use std::layout::*
use std::mech::*
use std::package::{Density, Style}
use std::package::ipc::*
use std::package::drawing::*

/// The side of the square post. Any pitch but 2.0 mm and 1.27 mm is taken for 2.54 mm.
fn post(pitch: Length) -> Length { if pitch == 2mm then 0.5mm else if pitch == 1.27mm then 0.4mm else 0.64mm }

/// The height of the insulator from Samtec's drawings: TSW (2.54 mm), TMM (2.0 mm), FTSH (1.27 mm).
fn housing(pitch: Length) -> Length { if pitch == 2mm then 1.5mm else if pitch == 1.27mm then 1.55mm else 2.54mm }

/// The finished hole: the diagonal of the post and an allowance (IPC-2222), to the nearest 0.05 mm.
fn hole(post: Length, density: Density) -> Length {
  floor((rss(post, post) + by_density(density, 0.15mm, 0.1mm, 0.05mm) + 0.025mm) / 0.05mm) * 0.05mm
}

/// `rows` of `n` pins. Pin 1 is square; the numbers run along the rows first, so pin `2 i + 1` of two rows stands beside
/// `2 i + 2`.
package PinHeaderPackage(rows: Int = 1, n: Int, pitch: Length = 2.54mm, density: Density = Nominal, style: Style = Style {}) -> [layout, body] {
  assert (rows == 1 or rows == 2) and n >= 1 and n <= 100 because "a pin header has 1 or 2 rows of 1 to 100 pins"
  assert pitch == 2.54mm or pitch == 2mm or pitch == 1.27mm because "pin headers have a pitch of 2.54, 2.0 or 1.27 mm"
  let square = post(pitch)
  let drill = hole(square, density)
  // Neighbouring pads keep 0.25 mm of copper clearance.
  let ring = by_density(density, 0.35mm, 0.35mm, 0.25mm)
  let land = round_down(min(drill + 2 * ring, pitch - 0.25mm))
  let places: [Point; rows * n] = (
    (2 * rem(index, rows) - (rows - 1)) * pitch / 2,
    ((n - 1) / 2 - floor(index / rows)) * pitch,
  )
  let pads: [Pad; rows * n] = pad(
    "{index + 1}", shape: if index == 0 then rect(land, land) else circle(land), at: places[index], layers: through,
    drill: drill,
  )
  let (hx, hy, half) = (rows * pitch / 2, n * pitch / 2, square / 2)
  let insulator = body(cuboid((-hx, -hy, 0mm), (hx, hy, housing(pitch))), material: Plastic)
  // A socket sits on the insulator; pin 1 is at the top.
  mating_face(at: (0mm, 0mm, housing(pitch)), rot: 270deg)
  let posts: [Body; rows * n] = body(
    cuboid(
      (places[index][0] - half, places[index][1] - half, -3mm), (places[index][0] + half, places[index][1] + half, 8.5mm),
    ),
    material: Gold,
  )

  let seen = rect(2 * hx, 2 * hy)
  let count = if n < 10 then "0{n}" else "{n}"
  footprint("PinHeader_{rows}x{count}_P{pitch / 1mm}mm_Vertical_{suffix(density)}", rows: rows)
  yard(pads, seen, courtyard_excess(density))
  assembled(seen)
  silkscreen(pads, seen, style: style)
}
