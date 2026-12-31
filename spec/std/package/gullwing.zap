/// Packages with leads that bend down and out on two sides: SOIC, TSSOP, SOT-23 and SOT-223.

use std::units::*
use std::geometry::*
use std::layout::*
use std::mech::*
use std::package::{Density, Land, Style}
use std::package::ipc::*
use std::package::drawing::*

struct GullWing {
  /// Between the tips of opposite leads (`E`).
  span: Length,
  /// How much of a lead lies on the board (`L`).
  foot: Length,
  /// The width of a lead (`b`).
  lead: Length,
  /// The body across the leads (`E1`) and along them (`D`).
  width: Length,
  length: Length,
  standoff: Length,
  height: Length,
  thickness: Length,
}

/// JEDEC MS-012, the narrow SOIC; the body grows with the number of pins.
fn soic_dims(pins: Int, pitch: Length) -> GullWing {
  GullWing {
    span: 6mm ± 0.2mm, foot: 0.4mm .. 1.27mm, lead: 0.31mm .. 0.51mm, width: 3.9mm,
    length: (pins / 2 - 1) * pitch + 1.1mm, standoff: 0.15mm, height: 1.55mm, thickness: 0.2mm,
  }
}

/// JEDEC TO-236 and MO-178, as TI's DBV.
let sot23_dims = GullWing {
  span: 2.6mm .. 3mm, foot: 0.3mm .. 0.6mm, lead: 0.3mm .. 0.5mm, width: 1.6mm, length: 2.9mm, standoff: 0.05mm,
  height: 1.1mm, thickness: 0.15mm,
}

/// JEDEC MO-153 as TI's PW0014A (4220202/B): span 6.2 to 6.6, body 4.3 to 4.5, lead 0.17 to 0.30, foot 0.50 to 0.75,
/// 1.2 mm high. Body lengths from TI's drawings PW0008A 3.0, PW0014A and PW0016A 5.0, PW0020A 6.5, PW0024A 7.8 mm.
fn tssop_dims(pins: Int) -> GullWing {
  GullWing {
    span: 6.2mm .. 6.6mm, foot: 0.5mm .. 0.75mm, lead: 0.17mm .. 0.3mm, width: 4.4mm,
    length: match pins { 8 => 3mm, 20 => 6.5mm, 24 => 7.8mm, _ => 5mm }, standoff: 0.1mm, height: 1.1mm,
    thickness: 0.13mm,
  }
}

/// JEDEC TO-261AA: what TI's drawing DCY0004A (span 6.7 to 7.3, lead 0.66 to 0.84, tab 2.9 to 3.1, foot 0.75 min) and
/// Diodes' package file SOT223 (body 6.45 to 6.55 x 3.45 to 3.55, foot 0.85 to 1.05) allow together.
let sot223_dims = GullWing {
  span: 6.7mm .. 7.3mm, foot: 0.75mm .. 1.05mm, lead: 0.66mm .. 0.84mm, width: 3.5mm, length: 6.5mm, standoff: 0.05mm,
  height: 1.65mm, thickness: 0.28mm,
}
let sot223_tab = 2.9mm .. 3.1mm

fn gullwing_land(d: GullWing, density: Density) -> Land {
  computed_land(d.span, d.foot, d.lead, goals_of(GullWing, density))
}

/// Where pin `i` (from 0) of two equal rows is: down the left side, then up the right one.
fn in_two_rows(i: Int, pins: Int, pitch: Length, center: Length) -> Point {
  let side = pins / 2
  let top = (side - 1) * pitch / 2
  if i < side then (-center, top - i * pitch) else (center, (i - side) * pitch - top)
}

fn molded(d: GullWing) -> Body {
  body(cuboid((-d.width / 2, -d.length / 2, d.standoff), (d.width / 2, d.length / 2, d.height)), material: Epoxy)
}

/// The side view (x, z) of a lead on the right: out of the body at half its height, down a slanted shoulder and along the
/// foot to the tip, `thickness` high everywhere.
fn lead_profile(d: GullWing) -> Region {
  // It starts inside the body, so that no face of it lies in a face of the body.
  let x0 = d.width / 2 - 0.05mm
  let x1 = middle(d.span) / 2
  let bend = x1 - middle(d.foot)
  let shoulder = d.width / 2 + round_down((bend - d.width / 2) / 3, grid: 1nm)
  let top = d.standoff + (d.height - d.standoff) / 2 + d.thickness / 2
  let t = d.thickness
  // No room for a shoulder: a flat lead, as SOT-563 and SOT-723 have it.
  if bend - d.width / 2 < t then polygon([(x0, 0mm), (x1, 0mm), (x1, t), (x0, t)]) else polygon([(x0, top - t), (shoulder, top - t), (bend, 0mm), (x1, 0mm), (x1, t), (bend, t), (shoulder, top), (x0, top)])
}

/// The lead that ends on a pad at `at`.
fn lead(d: GullWing, at: Point, width: Length) -> Body {
  let right = lead_profile(d)
  let profile = if at[0] < 0mm then right.mirror(axis: y) else right
  body(prism(profile, along: y, from: at[1] - width / 2, to: at[1] + width / 2), material: Metal)
}

package SoicPackage(pins: Int, pitch: Length = 1.27mm, density: Density = Nominal, style: Style = Style {}, land: Option<Land> = None) -> [layout, body] {
  assert pins >= 4 and pins <= 64 and rem(pins, 2) == 0 because "a SOIC has an even number of pins from 4 to 64"
  assert pitch >= 0.5mm because "a SOIC has a pitch of 0.5 mm or more"
  let d = soic_dims(pins, pitch)
  let l = land.or(gullwing_land(d, density))
  let pads: [Pad; pins] = pad(
    "{index + 1}", shape: rounded(land_length(l), l.x), at: in_two_rows(index, pins, pitch, land_center(l)),
  )
  let core = molded(d)
  let leads: [Body; pins] = lead(d, pads[index].at, middle(d.lead))

  let seen = rect(d.width, d.length)
  footprint("SOIC-{pins}_{d.width / 1mm}x{d.length / 1mm}mm_P{pitch / 1mm}mm_{suffix(density, land)}")
  yard(pads, seen, courtyard_excess(density))
  assembled(seen, pin1: true)
  silkscreen(pads, seen, pin1: true, style: style)
}

package TssopPackage(pins: Int, density: Density = Nominal, style: Style = Style {}, land: Option<Land> = None) -> [layout, body] {
  assert [8, 14, 16, 20, 24].contains(pins) because "a TSSOP at 0.65 mm has 8, 14, 16, 20 or 24 pins"
  let d = tssop_dims(pins)
  let l = land.or(gullwing_land(d, density))
  let pads: [Pad; pins] = pad(
    "{index + 1}", shape: rounded(land_length(l), l.x), at: in_two_rows(index, pins, 0.65mm, land_center(l)),
  )
  let core = molded(d)
  let leads: [Body; pins] = lead(d, pads[index].at, middle(d.lead))

  let seen = rect(d.width, d.length)
  footprint("TSSOP-{pins}_{d.width / 1mm}x{d.length / 1mm}mm_P0.65mm_{suffix(density, land)}")
  yard(pads, seen, courtyard_excess(density))
  assembled(seen, pin1: true)
  silkscreen(pads, seen, pin1: true, style: style)
}

/// Where the pins of a SOT-23 are, in steps of 0.95 mm: the side and the height.
fn sot23_places(pins: Int) -> [(Int, Int)] {
  match pins {
    3 => [(-1, 1), (-1, -1), (1, 0)],
    5 => [(-1, 1), (-1, 0), (-1, -1), (1, -1), (1, 1)],
    _ => [(-1, 1), (-1, 0), (-1, -1), (1, -1), (1, 0), (1, 1)],
  }
}

package Sot23Package(pins: Int, density: Density = Nominal, style: Style = Style {}, land: Option<Land> = None) -> [layout, body] {
  assert pins == 3 or pins == 5 or pins == 6 because "a SOT-23 has 3, 5 or 6 pins"
  let d = sot23_dims
  let l = land.or(gullwing_land(d, density))
  let places = sot23_places(pins)
  let pads: [Pad; places.len] = pad(
    "{index + 1}", shape: rounded(land_length(l), l.x),
    at: (places[index][0] * land_center(l), places[index][1] * 0.95mm),
  )
  let core = molded(d)
  let leads: [Body; places.len] = lead(d, pads[index].at, middle(d.lead))

  let seen = rect(d.width, d.length)
  footprint("SOT-23-{pins}_{suffix(density, land)}")
  yard(pads, seen, courtyard_excess(density))
  assembled(seen, pin1: true)
  silkscreen(pads, seen, pin1: true, style: style)
}

/// The tab is a pad of its own, or a second one of pin 2, the lead it is tied to.
package Sot223Package(tab: Int = 4, density: Density = Nominal, style: Style = Style {}, land: Option<Land> = None) -> [layout, body] {
  assert tab == 4 or tab == 2 because "the tab is pad 4, or pad 2 as the middle lead"
  let d = sot223_dims
  let l = land.or(gullwing_land(d, density))
  let wide = computed_land(d.span, d.foot, sot223_tab, goals_of(GullWing, density))
  let rows = [2.3mm, 0mm, -2.3mm]
  let leads: [Pad; 3] = pad("{index + 1}", shape: rounded(land_length(l), l.x), at: (-land_center(l), rows[index]))
  let p4 = pad("{tab}", shape: rect(land_length(l), wide.x), at: (land_center(l), 0mm))
  let core = molded(d)
  let feet: [Body; 3] = lead(d, leads[index].at, middle(d.lead))
  let tab_foot = lead(d, p4.at, middle(sot223_tab))

  let seen = rect(d.width, d.length)
  footprint("SOT-223-3_TabPin{tab}_{suffix(density, land)}")
  yard(leads + [p4], seen, courtyard_excess(density))
  assembled(seen, pin1: true)
  silkscreen(leads + [p4], seen, pin1: true, style: style)
}
