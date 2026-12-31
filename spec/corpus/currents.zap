// --- case: one_via
// 5 A run through 3 mm wide tracks and one via of 0.3 mm (0.80 A at 10 K). Four times that current would need 7 vias.
// `aux` has the same way and states nothing: that is said, not taken for good.
use std::units::*
use std::electrical::*
use std::fab::JlcpcbStandard2L
use std::connector::PinHeader
use std::passive::TestPoint

board Main() {
  net vin is Supply { current: 5A }
  net aux is Supply //~ info pdn.unstated
  let j = PinHeader(n: 1, i_rated: 10A) { pin: [vin] }
  let k = PinHeader(n: 1, i_rated: 10A) { pin: [aux] }
  let load = TestPoint() { p: vin }
  let more = TestPoint() { p: aux }
}
context Default {
  root: Main()
  target: JlcpcbStandard2L
}
// --- file: case.pcb.zap
use std::si::*

board_outline(rect(50mm, 30mm))
place(j, at: (-20mm, 5mm))
place(load, at: (20mm, 5mm), side: bottom)
place(k, at: (-20mm, -5mm))
place(more, at: (20mm, -5mm), side: bottom)
let t = track([j.pin[0], load.p], width: 3mm, path: [ //~ warning pdn.current
  via(id: "a", at: (0mm, 5mm), drill: 0.3mm, diameter: 0.6mm),
])
let u = track([k.pin[0], more.p], width: 3mm, path: [
  via(id: "a", at: (0mm, -5mm), drill: 0.3mm, diameter: 0.6mm),
])
max_drop(aux, max: 50mV) //~ warning pdn.drop

// --- case: long_rail
// 1 A through 80 mm of 0.4 mm wide copper, 200 squares of 0.49 mΩ, loses 98 mV. That warms it by less than 10 K.
use std::units::*
use std::electrical::*
use std::fab::JlcpcbStandard2L
use std::connector::PinHeader

component Sensor() {
  port vcc: Net
  require(vcc, voltage: 3.2V .. 3.6V)
  require(vcc, current: <= 1A)
}
board Main() {
  net v3 is Supply { voltage: 3.25V .. 3.3V }
  let j = PinHeader(n: 1, i_rated: 10A) { pin: [v3] }
  let load = Sensor() { vcc: v3 } //~ warning pdn.drop
}
context Default {
  root: Main()
  target: JlcpcbStandard2L
}
// --- file: case.pcb.zap
use std::si::*

board_outline(rect(100mm, 30mm))
place(j, at: (-42mm, 0mm))
place(load, at: (40mm, 0mm))
let t = track([j.pin[0], load.vcc], width: 0.4mm, path: [manual])
max_drop(v3, max: 50mV) //~ warning pdn.drop
let loose = max_drop(v3, max: 200mV)
