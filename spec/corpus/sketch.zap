// --- case: ok
// Entities and relations; a dimension may be a range. The solved entities are members of the sketch.
use std::units::*
use std::geometry::*

let s = sketch {
  let base = segment((0mm, 0mm), (10mm, 0mm))
  let left = segment((0mm, 0mm), (0mm, 5mm))
  let right = segment((10mm, 0mm), (10mm, 5mm))
  let top = segment((0mm, 5mm), (10mm, 5mm))
  let slope = construction(segment((0mm, 0mm), (3mm, 3mm)))
  let bow = arc(from: (10mm, 5mm), to: (12mm, 3mm), center: (10mm, 3mm))

  fixed(base.start)
  horizontal(base)
  vertical(left)
  parallel(base, top)
  perpendicular(base, right)
  coincident(base.end, right.start)
  coincident(base.start, left.start)
  coincident(left.end, top.start)
  coincident(right.end, top.end)
  equal(left, right)
  ratio(base, left, eq: 2)
  dist(base.start, base.end, eq: 10mm)
  dist_x(base.start, slope.end, eq: 3mm)
  dist_y(base.start, slope.end, eq: 3mm)
  angle(base, slope, eq: 45deg)
  coincident(slope.start, base.start)
  coincident(bow.start, right.end)
  tangent(bow, top)
  concentric(bow.center, (10mm, 3mm))
}

module Main() {
  assert s.left.length() in 4.999mm .. 5.001mm
  assert s.top.end == (10mm, 5mm)
}

// --- case: more_relations
use std::units::*
use std::geometry::*

let s = sketch {
  let a = segment((0mm, 0mm), (4mm, 0mm))
  let b = segment((6mm, 0mm), (9mm, 0mm))
  let m = segment((2mm, 0mm), (2mm, 3mm))
  fixed(a.start)
  fixed(a.end)
  fixed(b.end)
  collinear(a, b)
  dist(b.start, b.end, eq: 2mm)
  dir(m, eq: 90deg)
  midpoint(m.start, a)
  on(m.end, construction(circle(d: 5mm, center: (2mm, 0mm)).boundary()))
}
let axis_line = construction(segment((0mm, -10mm), (0mm, 10mm)))
let t = sketch {
  let p = segment((-3mm, 0mm), (-1mm, 0mm))
  let q = segment((1mm, 0mm), (3mm, 0mm))
  symmetric(p, q, about: axis_line)
}

// --- case: conflict
// Hard relations that cannot all hold name each other.
use std::units::*
use std::geometry::*

let s = sketch {
  let a = segment((0mm, 0mm), (10mm, 0mm))
  dist(a.start, a.end, eq: 10mm)
  dist_x(a.start, a.end, eq: 12mm) //~ error solve.conflict
}

// --- case: content
// A sketch holds entities and relations, nothing else.
use std::units::*
use std::geometry::*
use std::electrical::Net

let s = sketch {
  net a //~ error kind.body
  dist((0mm, 0mm), (1mm, 0mm), eq: 1V) //~ error units.mismatch
}

// --- case: missing_node
use std::geometry::*
use std::units::*
let s = sketch { let a = segment((0mm, 0mm), (1mm, 0mm)) }
let e = s.b //~ error type.unknown_member

// --- case: solved_values
// What reads a solved sketch is checked once it is solved; its entities start where they are written and move as little
// as the relations allow.
use std::units::*
use std::geometry::*

let s = sketch {
  let base = segment((0mm, 0mm), (10mm, 0mm))
  let side = segment((10mm, 0mm), (10mm, 5mm))
  let hole = circle(d: 3mm, center: (4mm, 2mm))
  let mark = (1mm, 1mm)
  fixed(base.start)
  horizontal(base)
  vertical(side)
  coincident(base.end, side.start)
  dist(base.start, base.end, eq: 12mm)
  dist_x(base.start, mark, eq: 2mm)
}
let frame = rect(s.base.length(), 5mm) - s.hole

module Main() {
  assert s.base.end == (12mm, 0mm) and s.side.end == (12mm, 5mm)
  assert s.mark == (2mm, 1mm)
  assert s.hole.centroid == (4mm, 2mm)
  assert translate(s.base.end, by: (0mm, 1mm)) == (12mm, 1mm)
  assert frame.area() in 53mm2 .. 60mm2
  assert distance(s.base.start, s.side.end) > 12.9mm
  assert along(s.base, pitch: 4mm).len == 4
  assert s.side.end == (10mm, 5mm) //~ error assert.failed
  assert frame.area() > 60mm2 //~ error assert.failed
}

// --- case: parametric
// A sketch may read parameters; the relation that a value breaks is named.
use std::units::*
use std::geometry::*

module Plate(width: Length, reach: Length) {
  let s = sketch {
    let edge = segment((0mm, 0mm), (4mm, 0mm))
    fixed(edge.start)
    dist(edge.start, edge.end, eq: width)
    dist_x(edge.start, edge.end, eq: reach) //~ error solve.conflict
  }
  assert s.edge.length() == width
}
module Main() {
  let good = Plate(width: 6mm, reach: 6mm)
  let bad = Plate(width: 6mm, reach: 7mm)
}

// --- case: unsupported
// The solver says which relation it cannot keep.
use std::units::*
use std::geometry::*

let s = sketch {
  let bend = spline([(0mm, 0mm), (1mm, 1mm), (2mm, 0mm)])
  let edge = segment((0mm, 0mm), (4mm, 0mm))
  fixed(edge.start)
  fixed(bend.start) //~ error solve.unsupported
  dist(edge.start, edge.at(50%), eq: 1mm) //~ error solve.unsupported
}

// --- case: over_fields
// A dimension that a relation states is known once the fields have settled; the sketch is solved then.
use std::units::*
use std::geometry::*

module Plate(width: Length) {
  let s = sketch {
    let edge = segment((0mm, 0mm), (4mm, 0mm))
    fixed(edge.start)
    dist(edge.start, edge.end, eq: width)
  }
  assert s.edge.end == (6mm, 0mm)
  assert rect(s.edge.length(), width).area() == 36mm2
  assert s.edge.end == (4mm, 0mm) //~ error assert.failed
}
module Slab(width: Length) {
  let s = sketch {
    let edge = segment((0mm, 0mm), (4mm, 0mm))
    dist(edge.start, edge.end, eq: width)
    dist(edge.start, edge.end, eq: 5mm) //~ error solve.conflict
  }
}
module Main() {
  let p = Plate()
  let q = Slab()
  p.width = 6mm
  q.width = 6mm
}

// --- case: no_shape
// The relations hold, but what they leave of the entity is no segment.
use std::units::*
use std::geometry::*

let s = sketch { //~ error solve.invalid_result
  let edge = segment((0mm, 0mm), (4mm, 0mm))
  dist_x(edge.start, edge.end, eq: 0mm)
}
