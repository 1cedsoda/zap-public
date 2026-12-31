// --- case: ok
// The device scale: two boards from their own files in one enclosure and a cable between them. Each board keeps its nets, a
// system net goes from the regulator over connector, cable and connector to the sensor.
use std::units::*
use std::conductor::system_net
use std::connector::Mate
use std::package::Package
use std::wiring::*
use ./main_board::MainBoard
use ./sensor_board::SensorBoard
use ./enclosure::{Enclosure, PhHousing}

device Main() {
  let main = MainBoard()
  let sensor = SensorBoard()
  // One size and one family for both ends; core 0 is pin 1.
  let loom = PlugCable(
    family: "JST PH", n: 4, section: gauge(Awg24), length: 45mm .. 55mm, i_rated: 2A, plug: Custom(PhHousing(n: 4)),
  )
  let at_main = Mate(family: "JST PH", n: 4) { plug: loom.a, socket: main.link }
  let at_sensor = Mate(family: "JST PH", n: 4) { plug: loom.b, socket: sensor.link }
  let case = Enclosure()

  // The supply crosses the device, and what the cable drops there and back leaves the sensor enough.
  assert (system_net(main.link.pin[0]) & nets of sensor).len == 1
  assert sensor.link.pin[0].voltage in 3.2V .. 3.4V
  assert 2 * loom.resistance * 0.1A <= 20mV
}
context Default { root: Main() }
// --- file: case.mech.zap
// The boards on their posts. Where the plugs are follows from their sockets.
place(main, at: case.main_at)
place(sensor, at: case.sensor_at)
// --- file: enclosure.zap
use std::units::*
use std::geometry::*
use std::mech::mating_face

/// An open tray for the two boards, 2 mm thick, with a post under each corner of a board.
module Enclosure(size: (Length, Length) = (110mm, 40mm), height: Length = 22mm, post: Length = 5mm) -> [body] {
  out main_at: Point3 = (5mm, 5mm, post)
  out sensor_at: Point3 = (81mm, 12mm, post)
}

/// The housing of a crimped plug, about as large as a JST PHR.
package PhHousing(n: Int) -> [body] {
  let half = (n - 1) * 1mm + 1.95mm
  body(cuboid((-half, -2.4mm, -2mm), (half, 2.4mm, 6mm)), material: Plastic)
  mating_face(at: (0mm, 0mm, 0mm))
}
// --- file: enclosure.mech.zap
let (w, d) = size
let wall = 2mm
let floor = body(cuboid((-wall, -wall, -wall), (w + wall, d + wall, 0mm)), material: Plastic)
let front = body(cuboid((-wall, -wall, 0mm), (w + wall, 0mm, height)), material: Plastic)
let back = body(cuboid((-wall, d, 0mm), (w + wall, d + wall, height)), material: Plastic)
let left = body(cuboid((-wall, 0mm, 0mm), (0mm, d, height)), material: Plastic)
let right = body(cuboid((w, 0mm, 0mm), (w + wall, d, height)), material: Plastic)
// The post under a corner of a board ends at its lower face.
let feet = [
  (7mm, 7mm), (43mm, 7mm), (7mm, 33mm), (43mm, 33mm), (83mm, 14mm), (103mm, 14mm), (83mm, 26mm), (103mm, 26mm),
]
let posts: [Body; 8] = body(cylinder(d: 3mm, height: post), at: (feet[index][0], feet[index][1], 0mm), material: Plastic)
// --- file: main_board.zap
use std::units::*
use std::electrical::*
use std::connector::*
use std::parts::Ap2112k33
use std::design::purpose
use std::passive::Resistor

/// Makes 3.3 V and reads the sensor.
board MainBoard() {
  port link: SocketFace(family: "JST PH", n: 4)

  net v5 is Supply { voltage: 5V ± 5%, protection: 1A }
  // The regulator limits its output current.
  net v3 is Supply { voltage: 3.3V ± 2%, protection: 1A }
  net gnd is Return
  net sda is I2C.sda
  net scl is I2C.scl
  connect link.pin, [v3, gnd, sda, scl]

  let j_in = TerminalBlock(n: 2, i_rated: 8A, v_rated: 160V, package: ScrewTerminal(2)) { pin: [v5, gnd] }
  let j_link = SocketConnector(family: "JST PH", n: 4, i_rated: 2A, package: JstPhSide(4)) { contact: link }
  let ldo = Ap2112k33() { vin: v5, vout: v3, en: v5, gnd: gnd }
  let r_sda = Resistor(value: 4.7kΩ ± 5%) { a: v3, b: sda }
  let r_scl = Resistor(value: 4.7kΩ ± 5%) { a: v3, b: scl }
  purpose(r_sda, PullUp(sda))
  purpose(r_scl, PullUp(scl))
}
// --- file: main_board.pcb.zap
board_outline(rect(40mm, 30mm, at: (20mm, 15mm)))
place(j_in, at: (6.5mm, 15mm), rot: 270deg)
place(j_link, at: (35.5mm, 15mm), rot: 90deg)
place(ldo, at: (20mm, 15mm))
place(r_sda, at: (27mm, 8mm))
place(r_scl, at: (27mm, 22mm))
route(all)
// --- file: sensor_board.zap
use std::units::*
use std::electrical::*
use std::connector::*
use std::passive::Capacitor
use std::parts::Tmp1075

/// The sensor at the end of the cable. Its nets have names of their own.
board SensorBoard() {
  port link: SocketFace(family: "JST PH", n: 4)

  net vdd is Supply { link.pin[0] }
  net ground is Return { link.pin[1] }

  let j1 = SocketConnector(family: "JST PH", n: 4, i_rated: 2A, package: JstPhSide(4)) { contact: link }
  let u1 = Tmp1075() {
    pwr: { vcc: vdd, gnd: ground },
    i2c: { sda: link.pin[2], scl: link.pin[3] },
    a0: ground, a1: ground, a2: ground, alert: nc,
  }
  let c1 = Capacitor(value: 100nF ± 10%) { a: vdd, b: ground }
}

// --- file: sensor_board.pcb.zap
board_outline(rect(24mm, 16mm, at: (12mm, 8mm)))
place(j1, at: (4.5mm, 8mm), rot: 270deg)
place(u1, at: (18mm, 8mm))
place(c1, at: (18mm, 13mm))
route(all)

// --- case: placed_by_an_out
// Where a board stands follows from a `let` of the enclosure that is declared after the `out`.
use std::units::*
use std::passive::TestPoint
use ./enclosure::Case

board Half() {
  net a
  let t: [TestPoint; 2] = TestPoint() { p: a }
}
device Main() {
  let case = Case()
  let a = Half()
  let b = Half()
}
// --- file: case.mech.zap
place(a, at: case.seat)
place(b, at: (0mm, 0mm, 20mm))
// --- file: enclosure.zap
use std::units::*
use std::geometry::Point3

module Case() -> [body] {
  out seat: Point3 = (0mm, 0mm, post)
  let post = 5mm
}

// --- case: collision
// A board that is plugged onto another stands where the connectors have it: there a part between the two is too high, and the
// upper one reaches into a wall. The two halves of the mate are made to be in each other.
use std::units::*
use std::connector::Mate
use std::fab::JlcpcbStandard2L
use ./lower::Lower
use ./upper::Upper

module Wall() -> [body] {
  body(cuboid((11mm, -5mm, -2mm), (13mm, 5mm, 20mm)))
}
device Main() {
  let lower = Lower()
  let upper = Upper() //~ error mech.collision "the board `upper`"
  let plugged = Mate(family: "stack", n: 4) { plug: lower.up, socket: upper.down }
  let wall = Wall()
}
context Default {
  root: Main()
  target: JlcpcbStandard2L
}
// --- file: parts.zap
use std::units::*
use std::geometry::*
use std::layout::*
use std::mech::*
use std::package::Package

/// A socket strip that is plugged down onto a header.
package Strip(n: Int) -> [layout, body] {
  let pads: [Pad; n] = pad(
    "{index + 1}", shape: circle(1.7mm), at: (0mm, ((n - 1) / 2 - index) * 2.54mm), layers: through, drill: 1mm,
  )
  body(cuboid((-1.27mm, -n * 1.27mm, 0mm), (1.27mm, n * 1.27mm, 8.5mm)))
  marking(courtyard(near), shape: rect(3mm, n * 2.54mm + 0.5mm))
  mating_face(at: (0mm, 0mm, 8.5mm), rot: 270deg)
}
package Block(high: Length) -> [layout, body] {
  marking(courtyard(near), shape: rect(4mm, 4mm))
  body(cuboid((-1.5mm, -1.5mm, 0mm), (1.5mm, 1.5mm, high)))
}
component Chip(high: Length, package: Package = Custom(Block(high: high))) {}
// --- file: lower.zap
use std::units::*
use std::connector::*
use std::package::*
use ./parts::Chip

board Lower() {
  port up: PlugFace(family: "stack", n: 4)
  let j = PlugConnector(family: "stack", n: 4, i_rated: 1A, package: PinHeader { n: 4 }) { contact: up }
  let low = Chip(high: 9mm)
  let tall = Chip(high: 14mm) //~ error mech.collision "`lower.tall`"
}
// --- file: lower.pcb.zap
board_outline(rect(20mm, 16mm))
place(j, at: (-7mm, 0mm))
place(low, at: (0mm, 4mm))
place(tall, at: (0mm, -4mm))
// --- file: upper.zap
use std::units::*
use std::connector::*
use std::package::*
use ./parts::Strip

board Upper() {
  port down: SocketFace(family: "stack", n: 4)
  let j = SocketConnector(family: "stack", n: 4, i_rated: 1A, package: Custom(Strip(n: 4))) { contact: down }
}
// --- file: upper.pcb.zap
board_outline(rect(24mm, 16mm))
place(j, at: (-7mm, 0mm), side: bottom)

// --- case: touching
// `mated` says it where nothing conducts over the contacts, such as a dummy plug. A place has to be a number that is
// there before the parts stand, so a distance between them is none.
use std::units::*
use std::connector::*
use std::mech::mated

board Half() {
  port link: SocketFace(family: "JST PH", n: 2)
  let j = SocketConnector(family: "JST PH", n: 2, i_rated: 2A) { contact: link }
}
board Lid() {
  port link: PlugFace(family: "JST PH", n: 2)
  let j = PlugConnector(family: "JST PH", n: 2, i_rated: 2A) { contact: link }
}
device Main() { //~ info mech.no_face "`b.j`"
  let a = Half() { link.pin: nc }
  let b = Lid() { link.pin: nc }
  mated(plug: b.link.pin, socket: a.link.pin)
}
// --- file: case.mech.zap
place(a, at: (0mm, 0mm, distance(a.j, b.j))) //~ error mech.unplaced "`a`"
// --- case: wrong_family
// Connectors mate only within one family and size.
use std::units::*
use std::electrical::*
use std::connector::*

board Half(n: Int = 3) {
  port link: SocketFace(family: "JST PH", n: n)
  let j = SocketConnector(family: "JST PH", n: n, i_rated: 2A) { contact: link }
}
board Lid() {
  port link: PlugFace(family: "JST XH", n: 3)
  let j = PlugConnector(family: "JST XH", n: 3, i_rated: 2A) { contact: link }
}
device Main() {
  let a = Half()
  let b = Lid()
  let m = Mate(family: "JST PH", n: 3) {
    plug: b.link, //~ error connect.kind_mismatch "JST XH"
    socket: a.link,
  }
}

// --- case: wrong_size
use std::units::*
use std::electrical::*
use std::connector::*

board Half(n: Int = 3) {
  port link: SocketFace(family: "JST PH", n: n)
  let j = SocketConnector(family: "JST PH", n: n, i_rated: 2A) { contact: link }
}
board Lid() {
  port link: PlugFace(family: "JST PH", n: 3)
  let j = PlugConnector(family: "JST PH", n: 3, i_rated: 2A) { contact: link }
}
device Main() {
  let a = Half(n: 4)
  let b = Lid()
  let m = Mate(family: "JST PH", n: 3) {
    plug: b.link,
    socket: a.link, //~ error connect.kind_mismatch "`n` is 3"
  }
}

// --- case: same_side
// Two sockets do not go into each other.
use std::units::*
use std::electrical::*
use std::connector::*

board Half() {
  port link: SocketFace(family: "JST PH", n: 2)
  let j = SocketConnector(family: "JST PH", n: 2, i_rated: 2A) { contact: link }
}
device Main() {
  let a = Half()
  let b = Half()
  let m = Mate(family: "JST PH", n: 2) {
    plug: b.link, //~ error connect.kind_mismatch
    socket: a.link,
  }
}

// --- case: crossed
// A cable with two cores crossed joins the supply of one board to the ground of the other. No net is wrong by itself.
use std::units::*
use std::electrical::*
use std::iface::Power
use std::passive::Resistor
use std::wiring::*

board Source() {
  port out: Power
  out.vcc.protection = 500mA
  let r = Resistor(value: 10kΩ) { a: out.vcc, b: out.gnd }
}
board Load() {
  port in_: Power
  let r = Resistor(value: 10kΩ) { a: in_.vcc, b: in_.gnd }
}
device Main() {
  let source = Source()
  let load = Load()
  let w = Cable(cores: 2, section: 0.5mm2, length: 200mm) { //~ error meaning.exclusive
    a: [source.out.vcc, source.out.gnd],
    b: [load.in_.gnd, load.in_.vcc],
  }
}

// --- case: core_count
// Five conductors do not fit a cable of four, and a core left over is stated.
use std::units::*
use std::electrical::Net
use std::passive::TestPoint
use std::wiring::*

device Main() {
  let p: [TestPoint; 5] = TestPoint()
  let q: [TestPoint; 4] = TestPoint()
  let w = Cable(cores: 4, section: 0.25mm2, length: 1m) {
    a: p.p, //~ error type.broadcast_keys
    b: q.p,
  }
  let v = Cable(cores: 4, section: 0.25mm2, length: 1m) { //~ error connect.unmatched
    a: p[0..4].p,
    b[0]: q[0].p, b[1]: q[1].p, b[2]: q[2].p,
  }
}

// --- case: contact_rating
// The supply lets through more than a contact is rated for, though the cores carry it.
use std::units::*
use std::electrical::*
use std::connector::*
use std::passive::TestPoint
use std::wiring::*

board Source() {
  port out: SocketFace(family: "JST PH", n: 1)
  net v is Supply { protection: 5A, out.pin[0] }
  let j = SocketConnector(family: "JST PH", n: 1, i_rated: 8A) { contact: out }
}
device Main() {
  let source = Source()
  let loom = PlugCable(family: "JST PH", n: 1, section: 0.5mm2, length: 100mm, i_rated: 2A) { //~ error assert.failed "contact is rated"
    b: { pin: [end.p] },
  }
  let end = TestPoint()
  let m = Mate(family: "JST PH", n: 1) { plug: loom.a, socket: source.out }
}

// --- case: other_medium
// Conductors know no medium: a heat pipe joins two thermal nets to one system net.
use std::units::*
use std::conductor::*
use std::thermal::Heat

component Chip() { port case: Heat }
component Fin() { port base: Heat }
module HeatPipe() {
  port hot: Heat
  port cold: Heat
  conducts(hot, cold)
}
device Main() {
  let u = Chip()
  let fin = Fin()
  let pipe = HeatPipe() { hot: u.case, cold: fin.base }
  assert system_net(u.case).len == 2
}
