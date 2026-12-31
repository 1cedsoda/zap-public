// --- case: ok
// Every child port is matched: in a port block, in a net body, by a later `connect`, by `nc`, by the rest marker.
use std::electrical::Net

component Reg() {
  port vin: Net
  port vout: Net
  port gnd: Net
  port en: Net
  port pg: Net
  port io: [Net; 4]
}
module Main() {
  port vin: Net
  port gnd: Net
  net v3 { u.vout }
  let u = Reg() { vin: vin, pg: nc, io[0]: vin, _: nc }
  connect u.gnd, gnd
}

// --- case: unmatched
use std::units::*
use std::electrical::Net
use std::passive::Resistor
use std::connector::PinHeader

module Main() {
  port vin: Net
  let j = PinHeader(n: 4, i_rated: 1A) { pin[0]: vin } //~ error connect.unmatched
  let r = Resistor(value: 1kΩ) { a: vin } //~ error connect.unmatched
}

// --- case: unknown_port
use std::units::*
use std::electrical::Net
use std::passive::Resistor

module Main() {
  port vin: Net
  let r = Resistor(value: 1kΩ) { a: vin, c: vin, _: nc } //~ error type.unknown_member
}

// --- case: own_port
// A module's own port must reach a pin, unless it is declared `= nc`.
use std::units::*
use std::electrical::Net
use std::passive::Resistor

module Main() {
  port a: Net
  port b: Net
  port spare: Net //~ error connect.port_unused
  port reserved: Net = nc
  let r = Resistor(value: 1kΩ) { a: a, b: b }
}

// --- case: nc_connected
use std::electrical::Net
use std::passive::TestPoint

module Main() {
  port vin: Net
  let tp = TestPoint() { p: nc } //~ error connect.nc_connected
  connect tp.p, vin
}

// --- case: rest_hides
// `_: nc` covers a supply pin: legal, and suspicious.
use std::electrical::*

component Chip8() {
  port vdd: Net is SupplyIn
  port io: Net
}
module Main() {
  port a: Net
  let u = Chip8() { io: a, _: nc } //~ warning connect.rest_hides
  //~^ warning erc.no_return
}

// --- case: interface_members
// An interface port is matched as a whole or member by member.
use std::electrical::Net
use std::iface::I2C

component Sensor() { port i2c: I2C }
module Main() {
  port sda: Net
  let whole = Sensor() { i2c: bus }
  let bus = I2C { sda: sda }
  let part = Sensor() { i2c: { sda: sda, _: nc } }
}
