/// Packages with terminations under the body: the square QFN with pins on four sides and the DFN with pins on two.

use std::units::*
use std::geometry::*
use std::layout::*
use std::mech::*
use std::package::{Density, Land, Style}
use std::package::ipc::*
use std::package::drawing::*
use std::package::gullwing::in_two_rows

/// The length of a termination (`L`).
let terminal = 0.3mm .. 0.5mm
/// Copper between the exposed pad and the lands at least.
let pad_gap = 0.15mm

/// The width of a termination (`b`): 0.18 to 0.30 mm at 0.5 mm (TI RGT0016C, JEDEC MO-220), 0.20 to 0.35 mm at 0.65 mm
/// (Diodes U-DFN2020-6 0.20 to 0.30, MO-229 to 0.35), else half the pitch ± 0.05 mm.
fn terminal_width(pitch: Length) -> Length {
  if pitch == 0.5mm then 0.18mm .. 0.3mm
  else if pitch == 0.65mm then 0.2mm .. 0.35mm
  else pitch / 2 - 0.05mm .. pitch / 2 + 0.05mm
}

/// The exposed pad `w` x `h`. A large one floats the part on too much solder, so about half of it gets paste.
fn exposed(id: String, w: Length, h: Length) -> Pad {
  pad(id, shape: rect(w, h), at: (0mm, 0mm), paste: -round_down(min(w, h) * 15%))
}

/// The termination at the left end of the row `at` of a body `width` wide, and at the right one.
fn terminal_body(across: Length, along: Length, width: Length, lead: Length) -> Body {
  let (out, inner) = (width / 2 + 0.02mm, width / 2 - middle(terminal))
  let (a, b) = if across < 0mm then (-out, -inner) else (inner, out)
  body(cuboid((a, along - lead / 2, 0mm), (b, along + lead / 2, 0.2mm)), material: Metal)
}

package QfnPackage(
  pins: Int,
  /// The side of the square body.
  size: Length,
  pitch: Length = 0.5mm,
  /// The side of the exposed pad; `0mm` derives it from the body.
  ep: Length = 0mm,
  density: Density = Nominal, style: Style = Style {},
  land: Option<Land> = None,
) -> [layout, body] {
  assert pins >= 8 and pins <= 256 and rem(pins, 4) == 0 because "a QFN has a multiple of 4 pins from 8 to 256"
  assert pitch >= 0.3mm because "a QFN has a pitch of 0.3 mm or more"
  assert pins / 4 * pitch <= size because "the pins of a side fit the body"
  let side = floor(pins / 4)
  let width = terminal_width(pitch)
  let goals = goals_of(NoLead, density)
  let l = land.or(computed_land(size ± 0.1mm, terminal, width, goals))
  let (c, long) = (land_center(l), land_length(l))
  // Each side runs counter-clockwise from pin 1 at the upper left; a side is the left one turned.
  let along: [Length; pins] = ((side - 1) / 2 - rem(index, side)) * pitch
  let pads: [Pad; pins] = pad(
    "{index + 1}",
    shape: if rem(floor(index / side), 2) == 0 then rounded(long, l.x) else rounded(l.x, long),
    at: match floor(index / side) {
      0 => (-c, along[index]),
      1 => (-along[index], -c),
      2 => (c, -along[index]),
      _ => (along[index], c),
    },
  )
  let ep_side = round_down(min(if ep > 0mm then ep else size - 1.3mm, l.g - 2 * pad_gap))
  let middle_pad = if ep_side > 0mm then [exposed("{pins + 1}", ep_side, ep_side)] else []

  let core = body(cuboid((-size / 2, -size / 2, 0.05mm), (size / 2, size / 2, 0.9mm)), material: Epoxy)
  let (out, inner, half) = (size / 2 + 0.02mm, size / 2 - middle(terminal), middle(width) / 2)
  let ends: [Body; pins] = body(
    match floor(index / side) {
      0 => cuboid((-out, along[index] - half, 0mm), (-inner, along[index] + half, 0.2mm)),
      1 => cuboid((-along[index] - half, -out, 0mm), (-along[index] + half, -inner, 0.2mm)),
      2 => cuboid((inner, -along[index] - half, 0mm), (out, -along[index] + half, 0.2mm)),
      _ => cuboid((along[index] - half, inner, 0mm), (along[index] + half, out, 0.2mm)),
    },
    material: Metal,
  )
  let slug = if ep_side > 0mm then [plate(ep_side, ep_side)] else []

  let seen = rect(size, size)
  let (b, e) = (size / 1mm, ep_side / 1mm)
  footprint("QFN-{pins}-1EP_{b}x{b}mm_P{pitch / 1mm}mm_EP{e}x{e}mm_{suffix(density, land)}")
  yard(pads + middle_pad, seen, goals.courtyard)
  assembled(seen, pin1: true)
  silkscreen(pads + middle_pad, seen, pin1: true, style: style)
}

/// The metal of an exposed pad.
fn plate(w: Length, h: Length) -> Body {
  body(cuboid((-w / 2, -h / 2, 0mm), (w / 2, h / 2, 0.05mm)), material: Metal)
}

package DfnPackage(
  /// On the two long sides, as a SOIC has them.
  pins: Int,
  width: Length,
  /// `0mm` makes the body square.
  length: Length = 0mm,
  pitch: Length = 0.5mm,
  ep_width: Length = 0mm,
  ep_length: Length = 0mm,
  /// The length of a termination; `0mm` is the usual one.
  short: Length = 0mm,
  density: Density = Nominal, style: Style = Style {},
  land: Option<Land> = None,
) -> [layout, body] {
  let long = if length > 0mm then length else width
  assert pins >= 2 and pins <= 64 and rem(pins, 2) == 0 because "a DFN has an even number of pins from 2 to 64"
  assert pitch >= 0.3mm because "a DFN has a pitch of 0.3 mm or more"
  assert pins / 2 * pitch <= long + 0.15mm because "the pins of a side fit the body"
  let lead = terminal_width(pitch)
  let goals = goals_of(NoLead, density)
  let end = if short.max > 0mm then short else terminal
  let l = land.or(computed_land(width ± 0.1mm, end, lead, goals))
  let pads: [Pad; pins] = pad(
    "{index + 1}", shape: rounded(land_length(l), l.x), at: in_two_rows(index, pins, pitch, land_center(l)),
  )
  let (w, h) = (round_down(min(ep_width, l.g - 2 * pad_gap)), round_down(ep_length))
  let has_pad = w > 0mm and h > 0mm
  let middle_pad = if has_pad then [exposed("{pins + 1}", w, h)] else []

  let core = body(cuboid((-width / 2, -long / 2, 0.03mm), (width / 2, long / 2, 0.6mm)), material: Epoxy)
  let ends: [Body; pins] = terminal_body(pads[index].at[0], pads[index].at[1], width, middle(lead))

  let seen = rect(width, long)
  let size = "{width / 1mm}x{long / 1mm}mm_P{pitch / 1mm}mm"
  let shown = if has_pad then "-1EP_{size}_EP{w / 1mm}x{h / 1mm}mm" else "_{size}"
  footprint("DFN-{pins}{shown}_{suffix(density, land)}")
  yard(pads + middle_pad, seen, goals.courtyard)
  assembled(seen, pin1: true)
  silkscreen(pads + middle_pad, seen, pin1: true, style: style)
}
