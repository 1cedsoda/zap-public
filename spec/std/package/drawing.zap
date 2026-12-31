/// What every generated footprint derives from its pads and its body in one way: courtyard, assembly drawing,
/// silkscreen with the mark of pin 1, and its name.

use std::units::*
use std::geometry::*
use std::layers::*
use std::layout::*
use std::package::{Density, Land, Style}



/// A land with corners rounded by a quarter of its shorter side, as IPC-7351C has them.
fn rounded(w: Length, h: Length) -> Region { rect(w, h, radius: min(w, h) / 4) }

/// The end of a name that tells the lands apart: the density level, or the land that replaced the computed one.
fn suffix(density: Density, land: Option<Land> = None) -> String {
  match land {
    Some(l) => "Z{l.z / 1mm}-G{l.g / 1mm}-X{l.x / 1mm}"
    None => match density { Most => "M", Nominal => "N", Least => "L" }
  }
}

/// The names of `n` pads from `first` on.
fn numbers(n: Int, first: Int = 1) -> [String] {
  let all: [String; n] = "{first + index}"
  all
}

fn placed(p: Pad) -> Region { p.shape.rotate(by: p.rot).translate(by: p.at) }

/// The least room of the part: pads and body, grown by `excess`, outward onto a grid of 0.01 mm.
fn yard(pads: [Pad], body: Region, excess: Length) -> Marking {
  let all = bounds(pads.map(placed) + [body], margin: excess)
  let (x0, y0) = all.bottom.start
  let (x1, y1) = all.top.start
  let grid = 0.01mm
  let (a, b) = ((floor(x0 / grid) * grid, floor(y0 / grid) * grid), (ceil(x1 / grid) * grid, ceil(y1 / grid) * grid))
  marking(courtyard(near), shape: polygon([a, (b[0], a[1]), b, (a[0], b[1])]))
}

/// The outline of the body for the assembly drawing, with a corner cut off at pin 1 where `pin1`.
fn assembled(body: Region, pin1: Bool = false) -> Line {
  let (x0, y0) = body.bottom.start
  let (x1, y1) = body.top.start
  let corner = min(1mm, (x1 - x0) / 4, (y1 - y0) / 4)
  let corners = if pin1 then [(x0 + corner, y1), (x0, y1 - corner)] else [(x0, y1)]
  line(fab(near), shape: boundary(polygon([(x0, y0), (x1, y0), (x1, y1)] + corners)), width: 0.1mm)
}

/// The outline of the body beside the pads. With `pin1` a line leads from the upper left corner to the outer end of the
/// first pad; it moves up where that pad is taller than the body.
fn silkscreen(pads: [Pad], body: Region, pin1: Bool = false, style: Style = Style {}) -> [Line] {
  let away = style.silk_clearance + style.silk_width / 2
  let edge = bounds([body], margin: style.silk_width)
  let (x0, y0) = edge.bottom.start
  let (x1, y1) = edge.top.start
  let free = pads.map((p) => bounds([placed(p)], margin: away))
  let corners = [(x0, y1), (x1, y1), (x1, y0), (x0, y0), (x0, y1)]
  let sides = [0, 1, 2, 3].map((i) => segment(corners[i], corners[i + 1]).cut(away: free, least: style.silk_width))
  let first = bounds([placed(pads[0])])
  let (outer, _) = first.bottom.start
  let (_, highest) = first.top.start
  let top = max(y1, highest + away)
  let mark = if pin1 and outer < x0 then [segment((outer, top), (x0, top))] else []
  line(silk(near), shape: sides[0] + sides[1] + sides[2] + sides[3] + mark, width: style.silk_width)
}
