/// The measures all standard symbols are drawn in. The connection points of pins lie on a grid of `square`.

use std::units::*
use std::geometry::*
use std::symbol::*

let square: Length = 2.54mm
let tenth: Length = square / 10
/// A sixth of a square, as traces are drawn, in whole nanometres.
let thin: Length = 0.423333mm

/// Half the width of a body across its axis, to the middle of its line: 1.7 squares over all, or 0.95 where something passes
/// close beside it.
fn half_width(compact: Bool = false) -> Length { if compact then 0.994834mm else 1.947334mm }

/// `x` down to a whole nanometre.
fn whole(x: Length) -> Length { floor(x / 0.000001mm) * 0.000001mm }

/// A point in tenths of a square.
fn t(x: Ratio, y: Ratio) -> Point { (tenth * x, tenth * y) }

fn drawn(points: [Point], width: Length = thin, pin: Option<String> = None) -> Stroke {
  stroke(polyline(points), width: width, pin: pin)
}
fn edged(points: [Point]) -> Stroke { stroke(boundary(polygon(points)), width: thin) }
fn solid(points: [Point]) -> Stroke { stroke(boundary(polygon(points)), width: 0mm, filled: true) }
