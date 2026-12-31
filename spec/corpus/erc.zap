// --- case: drivers
use std::units::*
use std::electrical::*

component Gate() { port q: Net is Output }
component Load() { port d: Net is Input }
module Main() {
  net x
  net y
  let a = Gate() { q: x }
  let b = Gate() { q: x } //~ error erc.driver_conflict
  let c = Load() { d: y } //~ warning erc.no_driver
  let d = Load() { d: y }
}

// --- case: sources
use std::units::*
use std::electrical::*

component Src(v: Voltage) {
  port o: Net
  provide(o, voltage: v)
}
module Main() {
  net x
  let a = Src(v: 3.3V) { o: x }
  let b = Src(v: 5V) { o: x } //~ warning erc.multiple_sources
}

// --- case: no_return
use std::electrical::*
component Chip() { port vdd: Net is Supply; port io: Net }
module Main() {
  net v is Supply
  net x
  let u = Chip() { vdd: v, io: x } //~ warning erc.no_return
  let w = Chip() { vdd: v, io: x } //~ warning erc.no_return
}

// --- case: ground_island
use std::electrical::*
component Chip() { port gnd: Net is Return; port io: Net }
module Main() {
  net g1 is Return
  net g2 is Return //~ warning erc.ground_island
  net x
  let a: [Chip; 3] = Chip() { gnd: g1, io: x }
  let b: [Chip; 2] = Chip() { gnd: g2, io: x }
}

// --- case: domain_crossing
use std::units::*
use std::electrical::*
component Chip() {
  port vdd: Net is Supply
  port gnd: Net is Return
  port io: Net
}
module Main() {
  net v3 is Supply { voltage: 3.3V }
  net v5 is Supply { voltage: 5V }
  net g is Return
  net x //~ warning erc.domain_crossing
  let a = Chip() { vdd: v3, gnd: g, io: x }
  let b = Chip() { vdd: v5, gnd: g, io: x }
}
