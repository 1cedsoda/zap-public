/// Packages with a tab that carries the heat.

use std::units::*
use std::geometry::*
use std::layout::*
use std::mech::*
use std::package::{Density, Land, Style}
use std::package::ipc::*
use std::package::drawing::*
use std::package::gullwing::{GullWing, in_two_rows, lead, lead_profile, molded, soic_dims}
use std::package::nolead::exposed

/// A narrow SOIC-8 with an exposed pad as pad 9: TI DDA0008B (drawing 4214849/B, "land pattern example": lands 1.55 x 0.6 mm,
/// 5.4 mm apart). There the copper under the part is 2.95 x 4.9 mm and the solder mask leaves `ep_width` x `ep_length` of it
/// open; here the pad is as large as that opening.
package SoicEp8Package(
  ep_width: Length = 2.71mm, ep_length: Length = 3.4mm, density: Density = Nominal, style: Style = Style {},
  land: Option<Land> = None,
) -> [layout, body] {
  let d = soic_dims(8, 1.27mm)
  let l = land.or(Land { z: 6.95mm, g: 3.85mm, x: 0.6mm })
  let pads: [Pad; 8] = pad(
    "{index + 1}", shape: rounded(land_length(l), l.x), at: in_two_rows(index, 8, 1.27mm, land_center(l)),
  )
  let slug = exposed("9", ep_width, ep_length)
  let core = molded(d)
  let leads: [Body; 8] = lead(d, pads[index].at, middle(d.lead))

  let seen = rect(d.width, d.length)
  footprint("SOIC-8-1EP_3.9x4.9mm_P1.27mm_EP{ep_width / 1mm}x{ep_length / 1mm}mm")
  yard(pads + [slug], seen, courtyard_excess(density))
  assembled(seen, pin1: true)
  silkscreen(pads + [slug], seen, pin1: true, style: style)
}
/// TO-252 (DPAK) with leads 1 and 3 and the tab as pad 2. The lands are those of TI's example layout for KVU0003A
/// (4218915/A: leads 2.75 x 1.0 mm 4.2 mm left of the middle, tab 6.15 x 5.55 mm 2.5 mm right of it). The body lies inside
/// that drawing's outline (body 5.97 to 6.22 x 6.35 to 6.70, leads 0.635 to 0.89, at most 2.52 high).
package To252Package(density: Density = Nominal, style: Style = Style {}) -> [layout, body] {
  let pitch = 2.28mm
  let p1 = pad("1", shape: rounded(2.75mm, 1mm), at: (-4.2mm, pitch))
  let p2 = pad("2", shape: rect(6.15mm, 5.55mm), at: (2.5mm, 0mm), paste: -0.3mm)
  let p3 = pad("3", shape: rounded(2.75mm, 1mm), at: (-4.2mm, -pitch))

  // The tab sticks out 1 mm behind the molded body.
  let core = body(cuboid((-2mm, -3.3mm, 0.1mm), (4.1mm, 3.3mm, 2.3mm)), material: Epoxy)
  let tab = body(cuboid((-1mm, -2.65mm, 0mm), (5.1mm, 2.65mm, 0.5mm)), material: Metal)
  let d = GullWing {
    span: 11.9mm .. 12.3mm, foot: 1.2mm .. 1.8mm, lead: 0.64mm .. 0.88mm, width: 6.1mm, length: 6.6mm, standoff: 0.1mm,
    height: 2.3mm, thickness: 0.5mm,
  }
  let half = middle(d.lead) / 2
  // Leads as of a package around the middle of the molded body: they end at x = -5 mm.
  let profile = lead_profile(d).mirror(axis: y).translate(by: (1.05mm, 0mm))
  let lead1 = body(prism(profile, along: y, from: pitch - half, to: pitch + half), material: Metal)
  let lead3 = body(prism(profile, along: y, from: -pitch - half, to: -pitch + half), material: Metal)
  // Pin 2 is cut off at the body; the tab carries it.
  let stub = body(cuboid((-2.6mm, -half, 0.95mm), (-1.95mm, half, 1.45mm)), material: Metal)

  let seen = rect(6.1mm, 6.6mm, at: (1.05mm, 0mm))
  footprint("TO-252-2_TabPin2_{suffix(density)}")
  yard([p1, p2, p3], seen, courtyard_excess(density))
  assembled(seen)
  silkscreen([p1, p2, p3], seen, style: style)
}

  /// SOT-89 (TO-243AA) with three pins, or with five as Ricoh and Diodes have it: pin 2 runs across under the body, where it is as
  /// wide as the tab. Nominal dimensions as libraries use them (leads 0.45 mm, 1.5 mm apart), not from a maker's drawing.
  package Sot89Package(pins: Int = 3, density: Density = Nominal, style: Style = Style {}) -> [layout, body] {
    assert pins == 3 or pins == 5 because "a SOT-89 has 3 or 5 pins"
    let span = if pins == 3 then 4.1mm else 4.35mm
    let foot = if pins == 3 then 0.5mm else 0.8mm
    let l = computed_land(span, foot, 0.45mm, goals_of(GullWing, density))
    let (long, c, wide) = (land_length(l), land_center(l), 0.7mm)
    let ends = if pins == 3 then [("1", -c, 1.5mm), ("3", -c, -1.5mm)]
      else [("1", -c, 1.5mm), ("3", -c, -1.5mm), ("4", c, -1.5mm), ("5", c, 1.5mm)]
    let outer: [Pad; ends.len] = pad(ends[index][0], shape: rounded(long, wide), at: (ends[index][1], ends[index][2]))
    // Lead 2 runs across under the body, where it is as wide as the tab.
    let tip = span / 2
    let cross = if pins == 3
      then rect(long, wide, at: (-c, 0mm)) + rect(tip + c - long / 2, 1.8mm, at: ((tip - c + long / 2) / 2, 0mm))
      else rect(2 * c + long, wide) + rect(0.8mm, 2mm)
    let middle_pad = pad("2", shape: cross, at: (0mm, 0mm))
    let core = body(cuboid((-1.25mm, -2.25mm, 0.05mm), (1.25mm, 2.25mm, 1.5mm)), material: Epoxy)
    let feet: [Body; ends.len] = foot_of(ends[index][1], ends[index][2], tip, 0.42mm)
    let strip = body(cuboid((-tip, -0.25mm, 0mm), (tip, 0.25mm, 0.4mm)), material: Metal)

    let seen = rect(2.5mm, 4.5mm)
    let pads = [outer[0], middle_pad] + outer.filter((p) => p.id != "1")
    footprint("SOT-89-{pins}_{suffix(density)}")
    yard(pads, seen, courtyard_excess(density))
    assembled(seen, pin1: true)
    silkscreen(pads, seen, pin1: true, style: style)
  }

  fn foot_of(across: Length, along: Length, tip: Length, width: Length) -> Body {
    let (a, b) = if across < 0mm then (-tip, -1mm) else (1mm, tip)
    body(cuboid((a, along - width / 2, 0mm), (b, along + width / 2, 0.4mm)), material: Metal)
  }

  /// A package with three lead positions on one side and a tab on the other.
  struct TabDims {
    name: String,
    pitch: Length,
    /// The molded body across the leads and along them.
    width: Length,
    length: Length,
    height: Length,
    /// From the tips of the leads to the end of the tab.
    span: Length,
    foot: Length,
    lead: Length,
    /// The metal of the tab: along the leads, across them, and how far it sticks out of the body.
    tab_length: Length,
    tab_width: Length,
    tab_out: Length,
  }
  /// TO-252 (DPAK), nominal, for a tab with a number of its own; [`To252Package`] is the usual one.
  let to252_dims = TabDims {
    name: "TO-252", pitch: 2.28mm, width: 6.1mm, length: 6.5mm, height: 2.3mm, span: 9.9mm, foot: 1.5mm, lead: 0.76mm,
    tab_length: 6mm, tab_width: 5.4mm, tab_out: 1mm,
  }
  /// TO-263 (D2PAK), nominal; how long the tab and the leads lie on the board follows Infineon's PG-TO263-3.
  let to263_dims = TabDims {
    name: "TO-263", pitch: 2.54mm, width: 9.25mm, length: 10mm, height: 4.4mm, span: 14.95mm, foot: 3mm, lead: 0.81mm,
    tab_length: 8.9mm, tab_width: 10mm, tab_out: 1mm,
  }

  /// The middle lead is cut off where the tab carries its pin, unless `middle_lead`; a tab with a number of its own has it.
  package PowerTabPackage(d: TabDims, tab: Int = 2, middle_lead: Bool = false, density: Density = Nominal, style: Style = Style {}) -> [layout, body] {
    assert tab == 2 or tab == 4 because "the tab is pad 2 as the middle lead, or pad 4"
    let goals = goals_of(GullWing, density)
    let end = d.width / 2 + d.tab_out
    let tip = end - d.span
    let (outer, inner) = (tip - goals.toe, tip + d.foot + goals.heel)
    let rows = if middle_lead or tab == 4 then [("1", d.pitch), ("2", 0mm), ("3", -d.pitch)] else [("1", d.pitch), ("3", -d.pitch)]
    // Leads that carry amperes get 0.2 mm on each side.
    let land = rounded(inner - outer, d.lead + 0.4mm)
    let feet: [Pad; rows.len] = pad(rows[index][0], shape: land, at: ((outer + inner) / 2, rows[index][1]))
    let (from, to) = (end - d.tab_length, end + goals.toe)
    let big = rect(to - from, d.tab_width + 0.4mm)
    let tab_pad = pad("{tab}", shape: big, at: ((from + to) / 2, 0mm), paste: -0.3mm)

    let core = body(cuboid((-d.width / 2, -d.length / 2, 0.1mm), (d.width / 2, d.length / 2, d.height)), material: Epoxy)
    let metal = body(cuboid((from, -d.tab_width / 2, 0mm), (end, d.tab_width / 2, 0.5mm)), material: Metal)
    let leads: [Body; rows.len] = body(
      cuboid((tip, rows[index][1] - d.lead / 2, 0mm), (0.1mm - d.width / 2, rows[index][1] + d.lead / 2, 0.5mm)), material: Metal,
    )
    let seen = rect(d.width, d.length)
    let pads = feet + [tab_pad]
    footprint("{d.name}-{if middle_lead or tab == 4 then 3 else 2}_TabPin{tab}_{suffix(density)}")
    yard(pads, seen, courtyard_excess(density))
    assembled(seen)
    silkscreen(pads, seen, style: style)
  }
