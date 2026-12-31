/// Packages by their dimensions, for those that have no name of their own: rows of leads of any width and pitch (SOIC-16W,
/// SSOP, MSOP, TSSOP), small transistor outlines (SC-70, SOT-523, SOT-563), leads on four sides (LQFP, TQFP), and no-lead
/// packages with four sides that are no square.

use std::units::*
use std::geometry::*
use std::layout::*
use std::mech::*
use std::package::{Density, Land, Style}
use std::package::ipc::*
use std::package::drawing::*
use std::package::gullwing::{GullWing, in_two_rows, lead, lead_profile, molded}
use std::package::nolead::{exposed, pad_gap, plate, terminal, terminal_width}

/// Copper between two lands of a row at least, so that a web of solder mask stays between them.
let row_gap = 0.15mm

fn general_land(d: GullWing, pitch: Length, density: Density) -> Land {
  let goals = goals_of(GullWing, density)
  // Behind a foot shorter than the fillet there is the body, not a lead to solder.
  let l = computed_land(d.span, d.foot, d.lead, Goals { ..goals, heel: min(goals.heel, d.foot.max) })
  Land { z: l.z, g: max(l.g, 0.2mm), x: min(l.x, pitch - row_gap) }
}

/// Where the pins are. Three and five are a transistor outline: two or three on the left, and on the right the middle one
/// or the outer two.
fn places(pins: Int, pitch: Length, center: Length) -> [Point] {
  match pins {
    3 => [(-center, pitch), (-center, -pitch), (center, 0mm)],
    5 => [(-center, pitch), (-center, 0mm), (-center, -pitch), (center, -pitch), (center, pitch)],
    _ => rows(pins, pitch, center),
  }
}

fn rows(pins: Int, pitch: Length, center: Length) -> [Point] {
  let all: [Point; pins] = in_two_rows(index, pins, pitch, center)
  all
}

package GullWingPackage(
  pins: Int, width: Length, length: Length, pitch: Length, span: Length, foot: Length, lead_width: Length, height: Length,
  ep_width: Length = 0mm, ep_length: Length = 0mm, density: Density = Nominal, style: Style = Style {}, land: Option<Land> = None,
) -> [layout, body] {
  assert pins == 3 or (pins >= 4 and pins <= 128 and rem(pins, 2) == 0) or pins == 5 because "two rows have an even number of pins from 4 to 128; 3 and 5 are a transistor outline"
  let d = GullWing {
    span: span, foot: foot, lead: lead_width, width: width, length: length, standoff: 0.1mm, height: height, thickness: 0.15mm,
  }
  let l = land.or(general_land(d, pitch, density))
  let at = places(pins, pitch, land_center(l))
  let pads: [Pad; pins] = pad("{index + 1}", shape: rounded(land_length(l), l.x), at: at[index])
  let slug = if ep_width > 0mm and ep_length > 0mm then [exposed("{pins + 1}", ep_width, ep_length)] else []
  let core = molded(d)
  let leads: [Body; pins] = lead(d, pads[index].at, middle(lead_width))

  let seen = rect(width, length)
  let size = "{width / 1mm}x{length / 1mm}mm_P{pitch / 1mm}mm"
  let shown = if slug.len > 0 then "-1EP_{size}_EP{ep_width / 1mm}x{ep_length / 1mm}mm" else "_{size}"
  let kind = if pins == 3 or pins == 5 then "SOT" else "SO"
  footprint("{kind}-{pins}{shown}_{suffix(density, land)}")
  yard(pads + slug, seen, courtyard_excess(density))
  assembled(seen, pin1: true)
  silkscreen(pads + slug, seen, pin1: true, style: style)
}

/// How many pins the left side of a package with four sides has: the longer side has more of them, one for each pitch.
fn pins_beside(pins: Int, width: Length, length: Length, pitch: Length) -> Int {
  floor((pins / 2 + round((length - width) / pitch)) / 2)
}

package QfpPackage(
  pins: Int, width: Length, length: Length = 0mm, pitch: Length, span: Length, foot: Length, lead_width: Length, height: Length,
  ep_width: Length = 0mm, ep_length: Length = 0mm, density: Density = Nominal, style: Style = Style {}, land: Option<Land> = None,
) -> [layout, body] {
  let long = if length > 0mm then length else width
  let beside = pins_beside(pins, width, long, pitch)
  let below = floor(pins / 2) - beside
  assert rem(pins, 2) == 0 and beside >= 1 and below >= 1 because "a QFP has pins on all four sides"
  assert (beside - 1) * pitch < long and (below - 1) * pitch < width because "the pins of a side fit the body"
  let across = GullWing {
    span: span, foot: foot, lead: lead_width, width: width, length: long, standoff: 0.1mm, height: height, thickness: 0.15mm,
  }
  let along = GullWing { ..across, span: span + (long - width), width: long, length: width }
  let (a, b) = (land.or(general_land(across, pitch, density)), general_land(along, pitch, density))
  let (top, right) = ((beside - 1) * pitch / 2, (below - 1) * pitch / 2)
  // Counter-clockwise from the upper left; the side and the place on it.
  let side: [Int; pins] = if index < beside then 0 else if index < beside + below then 1 else if index < 2 * beside + below then 2 else 3
  let step: [Length; pins] = (match side[index] { 0 => index, 1 => index - beside, 2 => index - beside - below, _ => index - 2 * beside - below }) * pitch
  let pads: [Pad; pins] = pad(
    "{index + 1}",
    shape: if rem(side[index], 2) == 0 then rounded(land_length(a), a.x) else rounded(b.x, land_length(b)),
    at: match side[index] {
      0 => (-land_center(a), top - step[index]),
      1 => (step[index] - right, -land_center(b)),
      2 => (land_center(a), step[index] - top),
      _ => (right - step[index], land_center(b)),
    },
  )
  let slug = if ep_width > 0mm and ep_length > 0mm then [exposed("{pins + 1}", ep_width, ep_length)] else []
  let core = molded(across)
  let leads: [Body; pins] = if rem(side[index], 2) == 0 then lead(across, pads[index].at, middle(lead_width))
    else lead_along(pads[index].at, along, middle(lead_width))

  let seen = rect(width, long)
  let size = "{width / 1mm}x{long / 1mm}mm_P{pitch / 1mm}mm"
  let shown = if slug.len > 0 then "-1EP_{size}_EP{ep_width / 1mm}x{ep_length / 1mm}mm" else "_{size}"
  footprint("QFP-{pins}{shown}_{suffix(density, land)}")
  yard(pads + slug, seen, courtyard_excess(density))
  assembled(seen, pin1: true)
  silkscreen(pads + slug, seen, pin1: true, style: style)
}

/// A lead above or below the body.
fn lead_along(at: Point, d: GullWing, width: Length) -> Body {
  let right = lead_profile(d)
  let profile = if at[1] < 0mm then right.mirror(axis: y) else right
  body(prism(profile, along: x, from: at[0] - width / 2, to: at[0] + width / 2), material: Metal)
}

package QuadNoLeadPackage(
  pins: Int, width: Length, length: Length, pitch: Length = 0.5mm, ep_width: Length = 0mm, ep_length: Length = 0mm,
  density: Density = Nominal, style: Style = Style {},
) -> [layout, body] {
  let beside = pins_beside(pins, width, length, pitch)
  let below = floor(pins / 2) - beside
  assert rem(pins, 2) == 0 and beside >= 1 and below >= 1 because "the package has pins on all four sides"
  assert (beside - 1) * pitch < length and (below - 1) * pitch < width because "the pins of a side fit the body"
  let lead = terminal_width(pitch)
  let goals = goals_of(NoLead, density)
  // In a small body the terminations of two sides meet at the corner; they are shorter there.
  let end = if min(width, length) < 1.9mm then 0.2mm .. 0.4mm else terminal
  let (a, b) = (computed_land(width ± 0.1mm, end, lead, goals), computed_land(length ± 0.1mm, end, lead, goals))
  let (top, right) = ((beside - 1) * pitch / 2, (below - 1) * pitch / 2)
  let side: [Int; pins] = if index < beside then 0 else if index < beside + below then 1 else if index < 2 * beside + below then 2 else 3
  let step: [Length; pins] = (match side[index] { 0 => index, 1 => index - beside, 2 => index - beside - below, _ => index - 2 * beside - below }) * pitch
  let places: [Point; pins] = match side[index] {
    0 => (-1mm, top - step[index]),
    1 => (step[index] - right, -1mm),
    2 => (1mm, step[index] - top),
    _ => (right - step[index], 1mm),
  }
  let pads: [Pad; pins] = pad(
    "{index + 1}",
    shape: if rem(side[index], 2) == 0 then rounded(land_length(a), a.x) else rounded(b.x, land_length(b)),
    at: if rem(side[index], 2) == 0 then (places[index][0] / 1mm * land_center(a), places[index][1])
      else (places[index][0], places[index][1] / 1mm * land_center(b)),
  )
  let (w, h) = (round_down(min(ep_width, a.g - 2 * pad_gap)), round_down(min(ep_length, b.g - 2 * pad_gap)))
  let has_pad = w > 0mm and h > 0mm
  let slug = if has_pad then [exposed("{pins + 1}", w, h)] else []

  let core = body(cuboid((-width / 2, -length / 2, 0.05mm), (width / 2, length / 2, 0.85mm)), material: Epoxy)
  let half = middle(lead) / 2
  let (x1, y1, t) = (width / 2 + 0.02mm, length / 2 + 0.02mm, middle(end))
  let ends: [Body; pins] = body(
    match side[index] {
      0 => cuboid((-x1, places[index][1] - half, 0mm), (t - x1, places[index][1] + half, 0.2mm)),
      1 => cuboid((places[index][0] - half, -y1, 0mm), (places[index][0] + half, t - y1, 0.2mm)),
      2 => cuboid((x1 - t, places[index][1] - half, 0mm), (x1, places[index][1] + half, 0.2mm)),
      _ => cuboid((places[index][0] - half, y1 - t, 0mm), (places[index][0] + half, y1, 0.2mm)),
    },
    material: Metal,
  )
  let metal = if has_pad then [plate(w, h)] else []

  let seen = rect(width, length)
  let size = "{width / 1mm}x{length / 1mm}mm_P{pitch / 1mm}mm"
  let shown = if has_pad then "-1EP_{size}_EP{w / 1mm}x{h / 1mm}mm" else "_{size}"
  footprint("QFN-{pins}{shown}_{suffix(density)}")
  yard(pads + slug, seen, goals.courtyard)
  assembled(seen, pin1: true)
  silkscreen(pads + slug, seen, pin1: true, style: style)
}
