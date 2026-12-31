/// Parts of a control cabinet: rail, protective devices, terminals (spec section 9.8).

use std::units::*
use std::electrical::*
use std::conductor::*
use std::package::*
use std::symbol::Symbol

/// A 35 mm mounting rail and the widths of what sits on it: `DinRail(length: 300mm, gear: [q1.width, x1.width])`.
component DinRail(length: Length, gear: [Length]) {
  assert gear.sum() <= length because "the devices are wider than the rail is long"

  out free: Length = length - gear.sum()
}

/// Tripping characteristics of IEC 60898-1.
enum TripCurve { B, C, D }

/// A circuit breaker. What is wired to `load` carries at most `i_n` for long. A system net ends here: the two sides are
/// protected by different devices.
component Breaker(
  poles: Int = 1,
  /// Rated current.
  i_n: Current,
  curve: TripCurve = C,
  width: Length = 17.5mm * poles,
  package: Package = Unspecified,
) {
  port line: [Net; poles]
  port load: [Net; poles]

  gen {
    for i in 0..poles {
      load[i].voltage = line[i].voltage
      load[i].protection = i_n
    }
  }
}

/// A feed-through terminal: one conductor on each side.
component Terminal(
  symbol: Symbol = Connector,
  i_rated: Current,
  width: Length = 5.2mm,
  package: Package = Unspecified,
) {
  port inner: Net
  port outer: Net

  conducts(inner, outer, kind: terminal)
  inner.voltage = outer.voltage
  assert not exceeds(inner, i_rated) because "the net's protection lets through more current than the terminal is rated for"
}

/// A terminal for the protective conductor.
component EarthTerminal(
  symbol: Symbol = Connector,
  width: Length = 5.2mm,
  package: Package = Unspecified,
) {
  port inner: Net is Earth
  port outer: Net is Earth

  conducts(inner, outer, kind: terminal)
  inner.voltage = outer.voltage
}

/// `n` feed-through terminals side by side: `inner` faces the cabinet, `outer` the field.
module TerminalStrip(n: Int, i_rated: Current, pitch: Length = 5.2mm) {
  port inner: [Net; n]
  port outer: [Net; n]

  let t: [Terminal; n] = Terminal(i_rated: i_rated, width: pitch) { inner: inner, outer: outer }

  out width: Length = pitch * n
}
