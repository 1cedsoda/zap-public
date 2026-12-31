/// Mounting holes, fiducials and test pads: what is made with the board and put on by nobody.

use std::units::*
use std::geometry::*
use std::layout::*
use std::layout
use std::package::Style
use std::package::drawing::*

/// A hole for a screw: bare with `pad` of `0mm`, else plated with a round pad of that diameter. It has no body; the
/// courtyard keeps parts away from the head of the screw (an M3 pan head is 5.5 mm across).
package MountingHolePackage(drill: Length = 3.2mm, pad: Length = 0mm, style: Style = Style {}) -> [layout, body] {
  assert drill > 0mm and drill <= 20mm because "a mounting hole has a drill of up to 20 mm"
  assert pad == 0mm or pad > drill because "the pad of a mounting hole is larger than its drill"
  let plated = pad > 0mm
  let size = if plated then pad else drill
  let p1 = layout::pad("1", shape: circle(size), at: (0mm, 0mm), layers: through, drill: drill, plated: plated)

  let seen = rect(size, size)
  footprint("MountingHole_{drill / 1mm}mm_{if plated then "Pad_{pad / 1mm}mm" else "NPTH"}")
  yard([p1], seen, 1mm)
  assembled(seen)
  silkscreen([p1], seen, style: style)
}

/// A round pad for a needle, open in the solder mask and without paste, as the package of a `TestPoint`.
package TestPad(d: Length = 1mm) -> [layout, body] {
  assert d > 0mm and d <= 10mm because "a test pad is up to 10 mm wide"
  let p1 = layout::pad("1", shape: circle(d), at: (0mm, 0mm), pasted: false)

  let seen = rect(d, d)
  footprint("TestPad_{d / 1mm}mm")
  yard([p1], seen, 0.25mm)
  assembled(seen)
}

/// The receptacle of a spring probe, soldered through a hole, with the probe in it: the tip is `reach` above the board, and
/// the wire side sticks out below.
package SpringProbePackage(drill: Length = 1.4mm, land: Length = 1.8mm, reach: Length = 8mm) -> [layout, body] {
  assert drill > 0mm and land > drill and reach > 0mm because "a probe stands in a hole with a land around it"
  let p1 = layout::pad("1", shape: circle(land), at: (0mm, 0mm), layers: through, drill: drill)
  let tube = body(cylinder(d: drill - 0.1mm, height: 0.6 * reach + 6mm), at: (0mm, 0mm, -6mm), material: Metal)
  let tip = body(cylinder(d: 0.6 * drill, height: 0.4 * reach), at: (0mm, 0mm, 0.6 * reach), material: Gold)

  let seen = rect(land, land)
  footprint("SpringProbe_{drill / 1mm}mm")
  yard([p1], seen, 0.05mm)
  assembled(seen)
}
/// A mark for the camera of a machine: copper of `d`, bare of solder mask within `clear`.
package FiducialPackage(d: Length = 1mm, clear: Length = 2mm) -> [layout, body] {
  assert d > 0mm and clear >= 1.5 * d because "the camera needs bare board around a fiducial"
  let p1 = layout::pad("1", shape: circle(d), at: (0mm, 0mm), mask: (clear - d) / 2, pasted: false)

  let seen = rect(clear, clear)
  footprint("Fiducial_{d / 1mm}mm_Mask{clear / 1mm}mm")
  yard([p1], seen, 0.25mm)
  assembled(seen)
}

/// A row of `n` bare holes from centre to centre `pitch`, along which a tab of a panel breaks. It has no courtyard: it lies
/// on the edge of a board, and what keeps parts away is the `break_line` of the tab.
package MouseBitesPackage(n: Int = 5, drill: Length = 0.6mm, pitch: Length = 0.95mm) -> [layout, body] {
  assert n >= 1 and n <= 50 because "a tab has a row of 1 to 50 holes"
  assert drill > 0mm and pitch > drill because "between two holes of a tab some board has to stay"
  let holes: [Pad; n] = layout::pad(
    "{index + 1}", shape: circle(drill), at: ((index - (n - 1) / 2) * pitch, 0mm), layers: through, drill: drill, plated: false,
  )
  footprint("MouseBites_{n}x{drill / 1mm}mm_P{pitch / 1mm}mm")
}
