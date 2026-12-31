// --- case: ok
// A land pattern, a symbol and a part that uses both.
use std::units::*
use std::electrical::*
use std::package::{Package, PadId}
use std::symbol::Symbol

package Land(pitch: Length = 2mm) -> [layout, body] {
  let p1 = pad("1", shape: rect(1mm, 1mm), at: (-pitch / 2, 0mm))
  let p2 = pad("2", shape: circle(d: 1.2mm), at: (pitch / 2, 0mm), rot: 90deg, layers: through, drill: 0.6mm)
  let silk_box = marking(silk(near), shape: outline(rect(4mm, 2mm), width: 0.15mm))
  let yard = marking(courtyard(near), shape: rect(4.5mm, 2.5mm))
  body(cuboid(from: (-1.5mm, -0.5mm, 0mm), to: (1.5mm, 0.5mm, 1mm)), material: Ceramic)
}
symbol Drawing() -> [schematic] {
  let frame = stroke(boundary(rect(5.08mm, 5.08mm)), width: 0.2mm)
  let mark = stroke(boundary(circle(d: 1mm)), filled: true)
  pin_anchor("a", at: (-5.08mm, 0mm), edge: left)
  pin_anchor("b", at: (5.08mm, 0mm), edge: right)
}
component Lamp(
  package: Package = Custom(Land(pitch: 3mm)),
  symbol: Symbol = Custom(Drawing()),
  pads: {Pin: PadId} = {a: 1, b: "2"},
) {
  port a: Net
  port b: Net
}
module Main() {
  port x: Net
  port y: Net
  let l = Lamp() { a: x, b: y }
}

// --- case: drawings
// Lines, names, holes and openings of a land pattern; a pad that names its pin; a contact of gold.
use std::units::*
use std::electrical::*
use std::package::{Package, PadId}

package Socket(pitch: Length = 2mm) -> [layout, body] {
  assert pitch > 1mm because "the pads would touch"
  footprint("Socket_P{pitch / 1mm}mm")
  pad("A", shape: rect(1mm, 2mm), at: (-pitch, 0mm), layers: through, slot: (0.6mm, 1.5mm), pin: "p")
  pad("B", shape: rect(1mm, 1mm), at: (pitch, 0mm), mask: 0.1mm, paste: -0.1mm, pin: "n")
  pad("fixing", shape: circle(d: 1mm), at: (0mm, 3mm), layers: through, drill: 1mm, plated: false)
  pad("shield", shape: rect(1mm, 1mm), at: (0mm, -3mm), pasted: false)
  line(silk(near), shape: polyline([(-3mm, 1mm), (-3mm, 4mm), (3mm, 4mm)]), width: 0.15mm)
  let dot = marking(silk(near), shape: circle(d: 0.5mm, center: (-3mm, 0mm)))
  let clear = marking(mask(near), shape: circle(d: 2mm, center: (0mm, 3mm)))
  let window = marking(paste(near), shape: rect(0.4mm, 0.4mm, at: (0mm, -3mm)))
  body(cuboid((-0.2mm, -0.2mm, 0mm), (0.2mm, 0.2mm, 1mm)), material: Gold)
}
component Jack(package: Package = Custom(Socket())) {
  port n: Net
  port p: Net
}
module Main() {
  let j = Jack() { _: nc }
}

// --- case: refused
// An assertion of a land pattern refuses its arguments at the part.
use std::units::*
use std::electrical::*
use std::package::Package

package Land(pitch: Length) -> [layout] {
  assert pitch > 1mm because "the pads would touch"
  pad("1", shape: rect(1mm, 1mm), at: (pitch, 0mm))
}
component Part(package: Package = Custom(Land(pitch: 0.5mm))) { port a: Net }
component Chip(package: Package = Soic(7)) { port a: Net }
module Main() {
  let p = Part() { _: nc } //~ error assert.failed "touch"
  let c = Chip() { _: nc } //~ error assert.failed
}

// --- case: no_effect
// What a land pattern cannot hold is said, not dropped.
use std::units::*
use std::electrical::*
use std::package::{Package, PadId}

package Socket() -> [layout] {
  pad("1", shape: rect(1mm, 1mm), at: (0mm, 0mm))
  keepout(rect(2mm, 2mm, at: (0mm, 3mm)), on: [near], of: copper) //~ error package.statement
  marking(glue(near), shape: circle(d: 1mm)) //~ error package.statement
  line(glue(far), shape: polyline([(0mm, 0mm), (1mm, 0mm)])) //~ error package.statement
  let edge = marking(outline, shape: rect(2mm, 2mm)) //~ error package.statement
}
component Antenna(package: Package = Custom(Socket()), pads: {Pin: PadId} = {a: 1}) {
  port a: Net
}
module Main() {
  port x: Net
  let u = Antenna() { a: x }
}

// --- case: symbols
// Pins find their places in standard drawings by name, those of several units each in its own.
use std::units::*
use std::electrical::*
use std::symbol::*

component Fet(symbol: Symbol = Nmos) {
  port g: Net
  port drain: Net
  port S: Net
}
component Dual(symbol: Symbol = OpAmp { units: 2 }) {
  port inn_a: Net
  port inn_b: Net
  port inp_a: Net
  port inp_b: Net
  port out_a: Net
  port out_b: Net
  port vcc: Net
}
component Single(symbol: Symbol = OpAmp {}) { //~ error symbol.pin "`inp_b`"
  port inp_a: Net
  port inp_b: Net
}
component Lamp(symbol: Symbol = Led) { //~ error symbol.pin "`shield`"
  port anode: Net
  port cathode: Net
  port shield: Net
}
module Main() {
  let f = Fet() { _: nc }
  let l = Lamp() { _: nc }
  let d = Dual() { _: nc }
  let s = Single() { _: nc }
}
// --- case: double_pad
use std::units::*
package Land() -> [layout, body] {
  pad("1", shape: rect(1mm, 1mm), at: (-1mm, 0mm))
  pad("1", shape: rect(1mm, 1mm), at: (1mm, 0mm)) //~ error fact.duplicate
}

// --- case: pad_unnamed
// A copper pad that the map leaves out is said, or the part says that it stays open. A hole that is not plated is none.
use std::units::*
use std::electrical::*
use std::package::*

package Land() -> [layout, body] {
  pad("1", shape: rect(1mm, 1mm), at: (-2mm, 0mm))
  pad("2", shape: rect(1mm, 1mm), at: (2mm, 0mm))
  pad("EP", shape: rect(1mm, 1mm), at: (0mm, 0mm))
  pad("", shape: circle(d: 1mm), at: (0mm, 3mm), layers: through, drill: 1mm, plated: false)
}
component Forgets(package: Package = Custom(Land()), pads: {Pin: PadId} = {a: 1, b: 2}) { //~ warning package.pad_unnamed
  port a: Net
  port b: Net
}
component Says(package: Package = Custom(Land()), pads: {Pin: PadId} = {a: 1, b: 2}, unconnected: PadId = "EP") {
  port a: Net
  port b: Net
}
module Main() {
  net x
  net y
  let f = Forgets() { a: x, b: y }
  let s = Says() { a: x, b: y }
}
// --- case: pad_map
// The pad map names pads the land pattern has, and every pin has one.
use std::units::*
use std::electrical::*
use std::package::*

package Land() -> [layout, body] {
  pad("1", shape: rect(1mm, 1mm), at: (-1mm, 0mm))
  pad("2", shape: rect(1mm, 1mm), at: (1mm, 0mm))
}
component Wrong(package: Package = Custom(Land()), pads: {Pin: PadId} = {a: 1, b: 3}) { //~ error package.pad
  port a: Net
  port b: Net
}
component Open(package: Package = Custom(Land()), pads: {Pin: PadId} = {a: 1, b: 2, c: []}) {
  port a: Net
  port b: Net
  port c: Net
}
component Missing(package: Package = Custom(Land()), pads: {Pin: PadId} = {a: 1}) { //~ error package.pad
  port a: Net
  port b: Net
}
module Main() {
  net x
  net y
  let w = Wrong() { a: x, b: y }
  let m = Missing() { a: x, b: y }
  let o = Open() { a: x, b: y, c: nc }
}

// --- case: pad_map_without_package
// The pads are known before the package is: the map waits for it, and holds once one is chosen.
use std::units::*
use std::electrical::*
use std::package::*

package Land() -> [layout, body] {
  pad("1", shape: rect(1mm, 1mm), at: (-1mm, 0mm))
  pad("8", shape: rect(1mm, 1mm), at: (1mm, 0mm))
}
component Amplifier(package: Package = Unspecified, pads: {Pin: PadId} = {a: 1, b: 8}) {
  port a: Net
  port b: Net
}
component Chosen(package: Package = Custom(Land()), pads: {Pin: PadId} = {a: 1, b: 9}) { //~ error package.pad
  port a: Net
  port b: Net
}
module Main() {
  net x
  net y
  let open = Amplifier() { a: x, b: y }
  let fits = Amplifier(package: Custom(Land())) { a: x, b: y }
  let wrong = Chosen() { a: x, b: y }
}

// --- case: facets
// A package draws no symbol, a symbol has no copper.
use std::units::*
use std::symbol::*
use std::layout
package Land() -> [layout, body] {
  stroke(boundary(rect(1mm, 1mm))) //~ error kind.facet
}
symbol Drawing() -> [schematic] {
  layout::pad("1", shape: rect(1mm, 1mm), at: (0mm, 0mm)) //~ error kind.facet
}

// --- case: through_needs_drill
use std::units::*
package Land() -> [layout, body] {
  pad("1", shape: circle(d: 1mm), at: (0mm, 0mm), layers: through) //~ error package.pad
}

// --- case: symbol_pins
// Every pin of the part leaves its drawing somewhere.
use std::units::*
use std::electrical::*
use std::symbol::*

symbol Drawing() -> [schematic] {
  stroke(boundary(rect(5.08mm, 5.08mm)))
  pin_anchor("a", at: (-5.08mm, 0mm), edge: left)
}
component Lamp(symbol: Symbol = Custom(Drawing())) { //~ error symbol.pin
  port a: Net
  port b: Net
}
module Main() {
  net x
  net y
  let l = Lamp() { a: x, b: y }
}
