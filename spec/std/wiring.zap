/// Wires and cables: conductors with a cross-section and a length, and what they may carry (spec section 9.8).

use std::units::*
use std::electrical::*
use std::conductor::*
use std::connector::{PlugConnector, PlugFace}
use std::package::Package

// ---- cross-sections --------------------------------------------------------------------------------------------

/// American wire gauges of stranded and solid copper.
enum Awg { Awg30, Awg28, Awg26, Awg24, Awg22, Awg20, Awg18, Awg16, Awg14, Awg12, Awg10 }

/// The cross-section of a gauge.
fn gauge(awg: Awg) -> Area {
  match awg {
    Awg30 => 0.0509mm2,
    Awg28 => 0.081mm2,
    Awg26 => 0.129mm2,
    Awg24 => 0.205mm2,
    Awg22 => 0.326mm2,
    Awg20 => 0.518mm2,
    Awg18 => 0.823mm2,
    Awg16 => 1.31mm2,
    Awg14 => 2.08mm2,
    Awg12 => 3.31mm2,
    Awg10 => 5.26mm2,
  }
}

// ---- what a conductor carries ------------------------------------------------------------------------------------

/// How a conductor is laid, by the reference methods of IEC 60364-5-52: single wires in a conduit or duct, a cable in
/// a conduit or duct, a cable on a wall, a cable on an open tray.
enum Laid { B1, B2, C, E }

struct Ampacity { section: Area, b1: Current, b2: Current, c: Current, e: Current }

/// Copper with PVC insulation at 40 °C, IEC 60204-1:2016 table 6: from 0.75 mm² for one three-phase circuit, below for
/// one pair of a control circuit.
let ampacities = [
  Ampacity { section: 0mm2, b1: 0A, b2: 0A, c: 0A, e: 0A },
  Ampacity { section: 0.2mm2, b1: 4.5A, b2: 4.3A, c: 4.4A, e: 4.4A },
  Ampacity { section: 0.5mm2, b1: 7.9A, b2: 7.5A, c: 7.5A, e: 7.8A },
  Ampacity { section: 0.75mm2, b1: 8.6A, b2: 8.5A, c: 9.8A, e: 10.4A },
  Ampacity { section: 1mm2, b1: 10.3A, b2: 10.1A, c: 11.7A, e: 12.4A },
  Ampacity { section: 1.5mm2, b1: 13.5A, b2: 13.1A, c: 15.2A, e: 16.1A },
  Ampacity { section: 2.5mm2, b1: 18.3A, b2: 17.4A, c: 21A, e: 22A },
  Ampacity { section: 4mm2, b1: 24A, b2: 23A, c: 28A, e: 30A },
  Ampacity { section: 6mm2, b1: 31A, b2: 30A, c: 36A, e: 37A },
  Ampacity { section: 10mm2, b1: 44A, b2: 40A, c: 50A, e: 52A },
  Ampacity { section: 16mm2, b1: 59A, b2: 54A, c: 66A, e: 70A },
  Ampacity { section: 25mm2, b1: 77A, b2: 70A, c: 84A, e: 88A },
  Ampacity { section: 35mm2, b1: 96A, b2: 86A, c: 104A, e: 110A },
]

/// What a copper conductor carries for long: the row of the table at or below `section`. Below 0.2 mm² the table has no
/// value and the result is 0 A; state `carries` of the wire or cable from its datasheet there.
fn ampacity(section: Area, laid: Laid = B2) -> Current {
  let rows = ampacities.filter((r) => r.section <= section)
  rows.map((r) => match laid { B1 => r.b1, B2 => r.b2, C => r.c, E => r.e }).max()
}

/// Copper at 20 °C, there and not back.
fn copper_resistance(section: Area, length: Length) -> Resistance { 0.0000000175Ω * 1m * length / section }

// ---- wire and cable ------------------------------------------------------------------------------------------------

/// One wire with both ends connected.
component Wire(
  section: Area,
  length: Length,
  color: WireColor = Black,
  laid: Laid = B1,
  /// What it carries for long; less where wires are bundled or the air is hotter than 40 °C.
  carries: Current = ampacity(section, laid: laid),
) {
  port a: Net
  port b: Net

  let core = conducts(a, b, kind: wire, section: section, length: length, color: color)
  a.voltage = b.voltage
  assert not exceeds(a, carries) because "the net's protection lets through more current than the wire carries"
  assert is_limited(a, carries) because "nothing limits the current of this supply to what the wire carries; state `protection` on a net of it"

  out resistance: Resistance = copper_resistance(section, length)
}

/// A cable with `cores` insulated cores. Core `i` joins `a[i]` and `b[i]`; a spare core is `nc` at both ends.
component Cable(
  cores: Int,
  section: Area,
  length: Length,
  laid: Laid = B2,
  /// What each core carries for long; less with many loaded cores or in air hotter than 40 °C.
  carries: Current = ampacity(section, laid: laid),
) {
  port a: [Net; cores]
  port b: [Net; cores]

  let core = conducts(a, b, kind: core, section: section, length: length)
  gen {
    for i in 0..cores {
      a[i].voltage = b[i].voltage
      assert not exceeds(a[i], carries) because "the net's protection lets through more current than a core carries"
      assert is_limited(a[i], carries) because "nothing limits the current of this supply to what a core carries; state `protection` on a net of it"
    }
  }

  /// Of one core.
  out resistance: Resistance = copper_resistance(section, length)
}

/// A cable with the same plug at both ends, pin `i` to pin `i`.
module PlugCable(
  family: String, n: Int, section: Area, length: Length,
  /// Rated current of a contact.
  i_rated: Current,
  carries: Current = ampacity(section),
  /// The housing with its `mating_face`: a device shows the plugs in their sockets and the cable between them.
  plug: Package = Unspecified,
) {
  port a: PlugFace(family: family, n: n)
  port b: PlugFace(family: family, n: n)

  let plug_a = PlugConnector(family: family, n: n, i_rated: i_rated, package: plug) { contact: a }
  let plug_b = PlugConnector(family: family, n: n, i_rated: i_rated, package: plug) { contact: b }
  let cable = Cable(cores: n, section: section, length: length, carries: carries) { a: a.pin, b: b.pin }

  out resistance: Resistance = cable.resistance
}
