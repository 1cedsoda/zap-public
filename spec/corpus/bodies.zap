// --- case: ok
// The mech file: solids of the module and the 3D pose of children. The doc file: drawings and sections.
use std::units::*
use std::electrical::Net
use std::mech::{MountingHole, PlatedMountingHole}

board Plate() {
  net gnd
  let hole: [MountingHole; 2] = MountingHole()
  let chassis: [PlatedMountingHole; 2] = PlatedMountingHole() { p: gnd }
}
module Main() {
  let plate = Plate()
}
// --- file: case.mech.zap
place(plate, at: (0mm, 0mm, 10mm), rot: 90deg)
let left = body(cylinder(d: 5mm, height: 10mm), material: Metal, at: (-20mm, 0mm, 0mm))
let right = body(cylinder(d: 5mm, height: 10mm), material: Metal, at: (20mm, 0mm, 0mm), rot: 45deg)
body(cuboid(from: (-30mm, -20mm, -2mm), to: (30mm, 20mm, 0mm)), material: Custom(name: "PETG"))
// --- file: case.doc.zap
section("Assembly", "Screw the plate onto the two posts.")
drawing("posts", sketch { let a = circle(d: 5mm, center: (-20mm, 0mm)); let b = circle(d: 5mm, center: (20mm, 0mm)) })

// --- case: orientation
// `tilt` turns about x and then about y, `rot` then about z. An enclosure is a module; where its posts are, it says with
// an `out`. A bought one is a component with a body and no package: it is a part of the BOM and not of the board.
use std::units::*
use std::electrical::Net
use std::geometry::Point3
use std::passive::TestPoint
use ./lid::Lid

module Enclosure() -> [body] {
  out post: Point3 = (0mm, 0mm, 5mm)
}
board Pcb() {
  net a
  let t = TestPoint() { p: a }
}
module Main() {
  let case = Enclosure()
  let lid = Lid()
  let pcb = Pcb()
}
// --- file: case.mech.zap
place(pcb, at: case.post)
place(lid, at: (0mm, 0mm, 20mm), rot: 90deg, tilt: (0deg, 180deg))
// --- file: lid.zap
component Lid() {}
// --- file: lid.mech.zap
body(cuboid(from: (-20mm, -10mm, 0mm), to: (20mm, 10mm, 2mm)), material: Glass, tilt: (180deg, 0deg))

// --- case: moved_twice
// Two statements about the place of one child agree or are in conflict.
use std::units::*
module Post() {}
module Block() {
  let post = Post()
}
module Main() {
  let block = Block()
}
// --- file: case.mech.zap
place(block, at: (0mm, 0mm, 0mm)) //~ error fact.conflict
let again = place(block, at: (0mm, 0mm, 1mm))
// --- case: errors
use std::units::*
use std::electrical::Net
use std::passive::TestPoint
module Main() {
  port a: Net
  let t = TestPoint() { p: a }
}
// --- file: case.mech.zap
place(t, at: (0mm, 0mm)) //~ error type.mismatch
body(rect(1mm, 1mm)) //~ error type.mismatch

// --- case: collision
// The pin of the case goes through the hole that is made for it, the post through the board and a part on it.
use std::units::*
use std::geometry::*
use std::fab::JlcpcbStandard2L
use std::mech::*
use ./pcb::Pcb

module Case() -> [body] {
  body(cylinder(d: 3mm, height: 10mm), at: (5mm, 5mm, -4mm))
}
module Post() -> [body] {
  body(cylinder(d: 1mm, height: 10mm), at: (20mm, 15mm, -4mm))
}
module Main() {
  let pcb = Pcb() //~ error mech.collision "`pcb.u`"
  let case = Case()
  let post = Post() //~ error mech.collision "the board"
}
context Default {
  root: Main()
  target: JlcpcbStandard2L
}
// --- file: pcb.zap
use std::units::*
use std::mech::MountingHole
use std::package::Package

package Block() -> [layout, body] {
  marking(courtyard(near), shape: rect(4mm, 4mm))
  body(cuboid(from: (-1.5mm, -1.5mm, 0mm), to: (1.5mm, 1.5mm, 2mm)))
}
component Chip(package: Package = Custom(Block())) {}
board Pcb() {
  let hole = MountingHole()
  let u = Chip()
  let v = Chip()
}
// --- file: pcb.pcb.zap
board_outline(rect(40mm, 30mm, at: (20mm, 15mm)))
place(hole, at: (5mm, 5mm))
place(u, at: (20mm, 15mm))
place(v, at: (30mm, 15mm))
