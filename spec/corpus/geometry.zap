// --- case: values
// Points, curves, areas, set operations, transforms and measures. `f(x, ..)` may be written `x.f(..)`.
use std::units::*
use std::geometry::*

module Main() {
  let a = rect(4mm, 2mm)
  let b = rect(2mm, 2mm, at: (4mm, 0mm))
  assert area(a + b) == 12mm2
  assert (a - rect(1mm, 1mm)).area() == 7mm2
  assert (a & rect(2mm, 10mm)).area() == 4mm2
  assert union([a, b]).area() == 12mm2
  assert polygon([(0mm, 0mm), (2mm, 0mm), (0mm, 2mm)]).area() == 2mm2
  assert centroid(a) == origin
  assert closed(polyline([(0mm, 0mm), (3mm, 0mm), (3mm, 1mm), (0mm, 1mm)])).area() == 3mm2

  assert translate((1mm, 1mm), by: (2mm, 0mm)) == (3mm, 1mm)
  assert rotate((1mm, 0mm), by: 90deg) == (0mm, 1mm)
  assert mirror((1mm, 2mm), axis: y) == (-1mm, 2mm)
  assert segment((0mm, 0mm), (4mm, 0mm)).at(25%) == (1mm, 0mm)

  assert distance((0mm, 0mm), (3mm, 4mm)) in 4.999mm .. 5.001mm
  assert length(segment((0mm, 0mm), (3mm, 4mm))) in 4.999mm .. 5.001mm
  assert length(arc(from: (1mm, 0mm), to: (0mm, 1mm), center: origin)) in 1.57mm .. 1.58mm
  assert circle(d: 2mm, center: (1mm, 0mm)).area() in 3.14mm2 .. 3.15mm2
  assert a.offset(1mm).area() in 23.1mm2 .. 23.2mm2
  assert outline(a, width: 0.5mm).area() == 5mm2
  assert rect(4mm, 2mm, radius: 1mm).area() in 7.1mm2 .. 7.2mm2
  assert fillet(a, radius: 1mm).area() in 7.1mm2 .. 7.2mm2
  assert slot(from: (0mm, 0mm), to: (2mm, 0mm), width: 1mm).area() in 2.7mm2 .. 2.8mm2
  assert length(boundary(a)) in 11.999mm .. 12.001mm
  let s = spline([(0mm, 0mm), (1mm, 1mm), (2mm, 0mm)])
  let c = construction(s)
  assert length(c) >= 2mm
}

// --- case: patterns
// Patterns are collections of points; their keys are lattice coordinates.
use std::units::*
use std::geometry::*

enum Size { Small, Large }
let spots = grid(pitch: (1mm, 2mm), n: (3, 3))
let sizes = alternate(spots, [Small, Large])

module Main() {
  let row = axis(n: 3, pitch: 2mm)
  assert row.len == 3 and row[2] == (4mm, 0mm)
  assert axis(n: 2, pitch: 1mm, dir: 90deg, origin: (5mm, 0mm))[1] == (5mm, 1mm)
  assert spots[(2, 1)] == (2mm, 2mm)
  assert grid(pitch: (1mm, 1mm), extent: rect(2mm, 2mm)).len == 9
  assert along(segment((0mm, 0mm), (6mm, 0mm)), pitch: 2mm).len == 4
  assert along(segment((0mm, 0mm), (6mm, 0mm)), n: 3)[1] == (3mm, 0mm)
  assert polar(center: origin, d: 4mm, n: 4)[1] == (0mm, 2mm)
  assert product(row, axis(n: 2, pitch: 1mm, dir: 90deg))[(1, 1)] == (2mm, 1mm)
  assert spots.clip(rect(1mm, 100mm, at: (2mm, 0mm))).len == 3
  assert sizes[(0, 1)] == Large and sizes[(1, 1)] == Small
}

// --- case: solids
use std::units::*
use std::geometry::*

module Main() {
  let base = cuboid(from: (0mm, 0mm, 0mm), to: (2mm, 1mm, 0.5mm))
  let pin = cylinder(d: 1mm, height: 3mm)
  let plate = extrude(rect(10mm, 10mm) - circle(d: 3.2mm), height: 1.6mm)
  let solids = [base, pin, plate]
  assert solids.len == 3
}

// --- case: missing_import
// An imported shape is a file of the project.
use std::units::*
use std::geometry::*
use std::layout::import_placement
let shell = import_shape("mech/none.dxf", layer: "BOARD") //~ error import.missing
let logo = import_raster("mech/none.png", width: 12mm, trace: halftone(pitch: 0.5mm)) //~ error import.missing
let body = step("mech/none.step") //~ error import.missing
let place = import_placement("mech/none.idx", name: "j1") //~ error import.missing

// --- case: not_exact
// A coordinate is one value; a range needs `.nominal`, `.min` or `.max`.
use std::units::*
use std::geometry::*
let a = rect(1mm .. 2mm, 1mm) //~ error type.not_exact
let b = rect((1mm ± 0.1mm).nominal, 1mm)
let c = circle(d: 3V) //~ error units.mismatch

// --- case: clip_too_late
// The keys of an instance collection are phase 1; a clip by solved geometry comes too late.
use std::units::*
use std::electrical::Net
use std::geometry::*
use std::passive::TestPoint

let s = sketch {
  let edge = segment((0mm, 0mm), (4mm, 0mm))
  dist(edge.start, edge.end, eq: 3mm .. 5mm)
}
let pts = axis(n: 5, pitch: 1mm).clip(rect(s.edge.length(), 1mm))

module Main() {
  port a: Net
  let t: {keys(pts): TestPoint} = TestPoint() { p: a } //~ error phase.too_late
}

// --- case: only_in_region
// A pattern only in one region: the points outside are left out and the others keep their keys.
use std::units::*
use std::electrical::Net
use std::geometry::*
use std::passive::TestPoint

let field = rect(10mm, 10mm, at: (4mm, 4mm))
let window = rect(5mm, 5mm, at: (2mm, 2mm)) - circle(d: 1mm, center: (2mm, 2mm))
let pts = grid(pitch: (2mm, 2mm), n: (4, 4)).clip(field & window)

module Main() {
  port a: Net
  let t: {keys(pts): TestPoint} = TestPoint() { p: a }
  assert pts.len == 8
  assert pts[(2, 1)] == (4mm, 2mm)
}
// --- file: case.pcb.zap
place(t, at: pts)

// --- case: replicated
// Points along construction lines on two axes, filled grids, alternation and a pattern limited to an area.
use std::units::*
use std::geometry::*

enum Kind { Signal, Ground }
let across = construction(segment((0mm, 0mm), (12mm, 0mm)))
let up = construction(segment((0mm, 0mm), (0mm, 6mm)))
let both = product(along(across, pitch: 3mm), along(up, n: 3))
let kinds = alternate(both, [Signal, Ground])
let field = rect(12mm, 6mm, at: (6mm, 3mm))
let keepout = circle(d: 4mm, center: (6mm, 3mm))

module Main() {
  assert both.len == 15
  assert both[(4, 2)] == (12mm, 6mm)
  assert kinds[(0, 0)] == Signal and kinds[(0, 1)] == Ground and kinds[(1, 1)] == Signal
  // The points that stay keep their keys and so their kind.
  let free = both.clip(field - keepout)
  assert free.len == 14
  assert free[(3, 1)] == (9mm, 3mm)
  assert alternate(free, [Signal, Ground])[(3, 1)] == kinds[(3, 1)]
  // A lattice that fills an area runs through its origin, whichever way the area lies.
  assert grid(pitch: (1mm, 1mm), extent: circle(d: 2mm)).len == 5
  assert grid(pitch: (2mm, 2mm), extent: rect(4mm, 4mm, at: (-3mm, 0mm)))[(-2, 1)] == (-4mm, 2mm)
  // The outline of an area starts at its leftmost corner and runs counter-clockwise.
  assert along(circle(d: 2mm).boundary(), n: 4)[1] == (0mm, -1mm)
  // Thirds of a millimetre are rounded one by one, so nothing adds up.
  assert along(segment((0mm, 0mm), (1mm, 0mm)), n: 4)[3] == (1mm, 0mm)
}

// --- case: clearances
// Outlines and clearances by subtracting offset areas.
use std::units::*
use std::geometry::*

let board = rect(20mm, 10mm)
let pads = [rect(2mm, 1mm, at: (-5mm, 0mm)), rect(2mm, 1mm, at: (5mm, 0mm))]
let ring = board - board.offset(-1mm)
let poured = board.offset(-0.5mm) - union(pads.map((p) => p.offset(0.2mm)))

module Main() {
  assert ring.area() == 56mm2
  assert ring.area() == outline(board, width: 1mm).area()
  assert poured.area() in 164.2mm2 .. 164.5mm2
  assert distance(poured, pads[0]) in 0.19mm .. 0.21mm
  assert distance(board, pads[0]) == 0mm
  assert (poured & union(pads)).area() == 0mm2
  assert board.left.start == (-10mm, 5mm) and board.top.end == (-10mm, 5mm)
  assert poured.area() > 165mm2 //~ error assert.failed
}

// --- case: impossible
// Shapes that do not exist, and lengths between two nanometres.
use std::units::*
use std::geometry::*
let a = rect(4mm, 2mm, radius: 3mm) //~ error geom.invalid
let b = circle(d: 0mm) //~ error geom.invalid
let c = polygon([(0mm, 0mm), (1mm, 0mm)]) //~ error geom.invalid
let d = arc(from: (1mm, 0mm), to: (0mm, 1mm), center: (1mm, 0mm)) //~ error geom.invalid
let e = segment((0mm, 0mm), (4mm, 0mm)).at(120%) //~ error geom.invalid
let f = grid(pitch: (1mm, 1mm)) //~ error geom.invalid
let g = segment((0mm, 0mm), (1mm, 0mm)).center //~ error geom.invalid
let h = grid(pitch: (1nm, 1nm), extent: rect(1m, 1m)) //~ error eval.budget
let i = axis(n: 3, pitch: 1mm / 3) //~ hint geom.rounded
let j = rect(3nm, 4nm) //~ hint geom.rounded
let k = rect(1mm, 1mm, at: rotate((1mm, 0mm), by: 30deg))

module Main() {
  assert i[2] == (0.666667mm, 0mm)
}
