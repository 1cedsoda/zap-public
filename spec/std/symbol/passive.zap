/// Parts with two pins on one axis: the first pin at the origin, the second to its right. A polarized part has its anode or
/// positive pin first. The body lies between two leads of a square; that of a resistor is longer.

use std::units::*
use std::geometry::*
use std::symbol::*
use std::symbol::lines::*

let first = square
let second = 3 * square

fn ends(pins: [String], length: Length = 4 * square, lead: Length = square) -> [PinAnchor] {
  [
    pin_anchor(pins[0], at: origin, edge: left, lead: lead),
    pin_anchor(pins[1], at: (length, 0mm), edge: right, lead: lead),
  ]
}
/// The lines on the axis from the leads to a body between `from` and `to`.
fn inner_leads(from: Length, to: Length) -> [Stroke] {
  [drawn([(first, 0mm), (from, 0mm)]), drawn([(to, 0mm), (second, 0mm)])]
}
fn bar(at: Length, half: Length) -> Stroke { drawn([(at, -half), (at, half)]) }

/// The leads of a resistor on to its narrow body.
fn inner(from: Length, to: Length) -> [Stroke] {
  [drawn([(1.5 * square, 0mm), (from, 0mm)]), drawn([(to, 0mm), (5.5 * square, 0mm)])]
}
/// A zigzag of six strokes.
/// IEC: a box.
symbol ResistorSymbol(pins: [String] = ["a", "b"], compact: Bool = false, style: SymbolStyle = ansi) -> [schematic] {
  let from = if compact then 2.5 * square else 1.5 * square
  let to = if compact then 4.5 * square else 5.5 * square
  let half = half_width(compact)
  let peaks = [0, 1, 2, 3, 4, 5].map((k) => (
    whole(from + (to - from) * (2 * k + 1) / 12),
    if k == 0 or k == 2 or k == 4 then half else -half,
  ))
  let body = match style {
    ansi => drawn([(from, 0mm)] + peaks + [(to, 0mm)])
    iec => edged([(from, half), (to, half), (to, -half), (from, -half)])
  }
  let more = if compact then inner(from, to) else []
  ends(pins, length: 7 * square, lead: 1.5 * square)
}

symbol CapacitorSymbol(pins: [String] = ["a", "b"], compact: Bool = false) -> [schematic] {
  let half = half_width(compact)
  let body = inner_leads(17 * tenth, 23 * tenth) + [bar(17 * tenth, half), bar(23 * tenth, half)]
  ends(pins)
}

/// A straight plate and a plus sign on the positive side, a thick plate on the negative one; IEC: two equal plates.
symbol PolarizedCapacitorSymbol(
  pins: [String] = ["pos", "neg"],
  compact: Bool = false,
  style: SymbolStyle = ansi,
) -> [schematic] {
  let half = half_width(compact)
  let negative = match style {
    ansi => solid([(22 * tenth, -half), (24 * tenth, -half), (24 * tenth, half), (22 * tenth, half)])
    iec => bar(23 * tenth, half)
  }
  let body = inner_leads(17 * tenth, 23 * tenth) + [
    bar(17 * tenth, half),
    negative,
    drawn([t(11, 7), t(15, 7)]),
    drawn([t(13, 5), t(13, 9)]),
  ]
  ends(pins)
}

/// Half a turn in steps of an eighth of it: cosine and sine.
let bump: [(Ratio, Ratio)] = [
  (1, 0), (0.9239, 0.3827), (0.7071, 0.7071), (0.3827, 0.9239), (0, 1), (-0.3827, 0.9239), (-0.7071, 0.7071), (-0.9239, 0.3827),
  (-1, 0),
]
fn bump_at(center: Length, half: Length) -> [Point] {
  bump.map((p) => {
    let (c, s) = p
    (center - square / 2 * c, whole(half * s))
  })
}

symbol InductorSymbol(pins: [String] = ["a", "b"], compact: Bool = false) -> [schematic] {
  let half = half_width(compact)
  drawn(bump_at(1.5 * square, half) + bump_at(2.5 * square, half))
  ends(pins)
}

symbol FerriteSymbol(pins: [String] = ["a", "b"], compact: Bool = false) -> [schematic] {
  let half = half_width(compact)
  let leads = inner_leads(12 * tenth, 28 * tenth)
  let body = stroke(boundary(rect(16 * tenth, 2 * half, at: (2 * square, 0mm), radius: 2 * tenth)), width: thin, filled: true)
  ends(pins)
}

/// A quartz between plates of the half length `half`.
fn quartz(half: Length) -> [Stroke] {
  inner_leads(13 * tenth, 27 * tenth) + [
    bar(13 * tenth, half),
    bar(27 * tenth, half),
    edged([t(16, 7), t(24, 7), t(24, -7), t(16, -7)]),
  ]
}
/// A quartz with its two plates; `CrystalCaseSymbol` has the case too.
symbol CrystalSymbol(pins: [String] = ["a", "b"], compact: Bool = false) -> [schematic] {
  let half = half_width(compact)
  let body = quartz(half)
  ends(pins)
}

symbol CrystalCaseSymbol() -> [schematic] {
  let body = quartz(8 * tenth)
  // The case: a bar under the crystal, joined to its pin.
  let case = drawn([t(12, -10), t(28, -10)])
  pin_anchor("a", at: origin, edge: left, lead: square, also: ["x1", "xin", "1"])
  pin_anchor("b", at: t(40, 0), edge: right, lead: square, also: ["x2", "xout", "2"])
  pin_anchor("gnd", at: t(20, -20), edge: bottom, lead: square, also: ["case", "lid"])
}

/// What the bar at the cathode of a diode says about its kind.
enum DiodeKind {
  Plain,
  /// Two small hooks, one each way.
  Schottky,
  /// Bent at its ends.
  Zener,
  /// Bent the other way.
  Tvs,
  /// Two arrows of light.
  Led,
}

/// ANSI: a filled triangle; IEC: an open one with the line of the leads through it, and a Zener diode has one hook.
symbol DiodeSymbol(
  kind: DiodeKind = Plain,
  pins: [String] = ["anode", "cathode"],
  compact: Bool = false,
  style: SymbolStyle = ansi,
) -> [schematic] {
  let half = half_width(compact)
  let tip = 28 * tenth
  let (before, behind) = (26 * tenth, 30 * tenth)
  let leads = inner_leads(if style == iec then tip else 12 * tenth, tip)
  let triangle = [(12 * tenth, -half), (12 * tenth, half), (tip, 0mm)]
  let body = if style == iec then edged(triangle) else solid(triangle)
  let bent = match kind {
    Zener => if style == iec then [(before, half), (tip, half), (tip, -half)]
      else [(before, -half - tenth), (tip, -half), (tip, half), (behind, half + tenth)]
    Tvs => [(behind, -half - tenth), (tip, -half), (tip, half), (behind, half + tenth)]
    Schottky => [
      (before, -half + 2 * tenth), (before, -half), (tip, -half), (tip, half), (behind, half), (behind, half - 2 * tenth),
    ]
    _ => [(tip, -half), (tip, half)]
  }
  let cathode = drawn(bent)
  let rays = if kind == Led then light(17 * tenth, half) + light(23 * tenth, half) else []
  ends(pins)
}
/// An arrow away from the body, around `x`.
fn light(x: Length, half: Length) -> [Stroke] {
  let end = (x + 3 * tenth, half + 6 * tenth)
  [
    drawn([(x - 2 * tenth, half + tenth), end]),
    drawn([(x + tenth, half + 6 * tenth), end, (x + 3 * tenth, half + 4 * tenth)]),
  ]
}
