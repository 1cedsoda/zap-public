// Eight inputs of 0 V to 10 V for a converter that takes 3.3 V: four times the same pair of channels, the capacitors on the
// bottom, right below the amplifiers.
use std::units::*
use std::electrical::*
use std::design::*
use std::passive::Capacitor
use std::connector::PinHeader2
use std::package::*
use std::mech::MountingHole
use ./pair::Pair

board Main() {
  net v3 is Supply { voltage: 3.3V ± 5% }
  net gnd is Return

  let pair: [Pair; 4] = Pair() { v3: v3, gnd: gnd }
  let c_bulk = Capacitor(value: 10µF ± 10%, v_rated: >= 10V, dielectric: X5R, package: ChipCap(I0805)) { a: v3, b: gnd }
  purpose(c_bulk, Bulk(v3))
  let j_out = PinHeader2(n: 5, i_rated: 1A) {
    a: [v3, pair[0].out[0], pair[1].out[0], pair[2].out[0], pair[3].out[0]],
    b: [gnd, pair[0].out[1], pair[1].out[1], pair[2].out[1], pair[3].out[1]],
  }
  let hole: [MountingHole; 4] = MountingHole()
}
