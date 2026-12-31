/// Transistors and amplifiers. Their pins have fixed sides, so a pin is found by its name.

use std::units::*
use std::geometry::*
use std::symbol::*
use std::symbol::lines::*

fn arrow(tip: Point, a: Point, b: Point) -> Stroke { solid([tip, a, b]) }
fn case_ring() -> Stroke { stroke(boundary(circle(d: 24 * tenth, center: t(15, 0))), width: thin) }

/// An NPN transistor, or a PNP one.
symbol BipolarSymbol(pnp: Bool = false) -> [schematic] {
  let head = if pnp then arrow(t(13, -4), t(14.7, -8.1), t(17.3, -5.1)) else arrow(t(20, -10), t(18.3, -5.9), t(15.7, -8.9))
  let body = [
    case_ring(),
    drawn([t(12, -7), t(12, 7)], width: 2 * thin),
    drawn([t(12, 3), t(20, 10)]),
    drawn([t(12, -3), t(20, -10)]),
  ]
  pin_anchor("base", at: origin, edge: left, lead: 12 * tenth, also: ["b"])
  pin_anchor("collector", at: t(20, 20), edge: top, lead: square, also: ["c"])
  pin_anchor("emitter", at: t(20, -20), edge: bottom, lead: square, also: ["e"])
}

/// A piece of the channel of a MOSFET.
fn channel(low: Ratio, high: Ratio) -> Stroke { drawn([t(14, low), t(14, high)], width: whole(1.5 * thin)) }
/// An enhancement MOSFET with its body joined to the source: the arrow points into the channel of an N type, out of that of
/// a P type.
symbol MosfetSymbol(p_channel: Bool = false) -> [schematic] {
  let head = if p_channel then arrow(t(19.5, 0), t(15.5, 2), t(15.5, -2)) else arrow(t(14, 0), t(18, 2), t(18, -2))
  let body = [
    case_ring(),
    drawn([t(10, -7), t(10, 7)]),
    channel(-8, -4),
    channel(-2, 2),
    channel(4, 8),
    drawn([t(14, 6), t(20, 6)]),
    drawn([t(14, -6), t(20, -6)]),
    drawn([t(14, 0), t(20, 0), t(20, -6)]),
  ]
  // A body with a pin of its own is joined to the source here.
  stroke(boundary(circle(d: 2 * tenth, center: t(20, 0))), width: 0mm, filled: true, pin: "bulk")
  pin_anchor("gate", at: origin, edge: left, lead: square, also: ["g"])
  pin_anchor("drain", at: t(20, 20), edge: top, lead: 14 * tenth, also: ["d"])
  pin_anchor("source", at: t(20, -20), edge: bottom, lead: 14 * tenth, also: ["s"])
  pin_anchor("bulk", at: t(30, 0), edge: right, lead: square, also: ["b", "body"])
}

/// One amplifier; a part with several has one drawing for each. ANSI: a triangle; IEC: a box with a small one in it.
symbol OpAmpSymbol(style: SymbolStyle = ansi) -> [schematic] {
  let outline = match style {
    ansi => [edged([t(10, 20), t(40, 0), t(10, -20)])]
    iec => [
      edged([t(10, 20), t(40, 20), t(40, -20), t(10, -20)]),
      edged([t(22, 16), t(28, 13), t(22, 10)]),
    ]
  }
  let body = outline + [
    drawn([t(13, 10), t(17, 10)]),
    drawn([t(13, -10), t(17, -10)]),
    drawn([t(15, -12), t(15, -8)]),
  ]
  // The supplies end at the edge of the box, or on the sloping sides of the triangle.
  let supply = if style == iec then square else 17 * tenth
  pin_anchor("inn", at: t(0, 10), edge: left, lead: square, also: ["in_n", "inm", "minus", "neg", "in-", "inv"])
  pin_anchor("inp", at: t(0, -10), edge: left, lead: square, also: ["in_p", "plus", "pos", "in+", "noninv"])
  pin_anchor("out", at: t(50, 0), edge: right, lead: square, also: ["output", "o"])
  pin_anchor("vcc", at: t(20, 30), edge: top, lead: supply, also: ["vdd", "vp", "v_pos", "vpos", "v+", "pwr"])
  pin_anchor("vee", at: t(20, -30), edge: bottom, lead: supply, also: ["vss", "gnd", "vn", "v_neg", "vneg", "v-"])
}
