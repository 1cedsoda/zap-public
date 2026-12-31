/// The picture of a part whose package is not decided.

use std::units::*
use std::geometry::*
use std::layers::*
use std::layout::*
use std::mech::*

/// Two columns of square pads, numbered counter-clockwise from the upper left as a DIP's.
package PlaceholderPackage(pins: Int) -> [layout, body] {
  let (side, pitch, gap, margin) = (0.6mm, 1.27mm, 3mm, 0.25mm)
  let rows = ceil(pins / 2)
  let top = (rows - 1) * pitch / 2
  let pads: [Pad; pins] = pad(
    "{index + 1}", shape: rect(side, side), mask: 0mm, pasted: false,
    at: if pins == 1 then origin else if index < rows then (-gap / 2, top - index * pitch) else (gap / 2, (index - rows) * pitch - top),
  )
  let columns = pins > 1
  let (w, h) = (if columns then gap - side else side, if columns then 2 * top + side else side)
  let box = body(cuboid((-w / 2, -h / 2, 0mm), (w / 2, h / 2, 1mm)), material: Epoxy)
  footprint("Placeholder-{pins}")
  marking(courtyard(near), shape: rect(if columns then gap + side + 2 * margin else side + 2 * margin, h + 2 * margin))
}
