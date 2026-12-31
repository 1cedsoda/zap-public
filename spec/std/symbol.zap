/// The drawings of the standard symbol library, and the facts of a `symbol` module.

use std::units::*
use std::geometry::*

/// How a part is drawn. `Custom` takes a `symbol` module of the project.
enum Symbol {
  Auto,
  Resistor, Capacitor, PolarizedCapacitor, Inductor, Ferrite,
  Diode, Schottky, Zener, Tvs, Led,
  Crystal, CrystalCase,
  Npn, Pnp, Nmos, Pmos,
  OpAmp { units: Int = 1 },
  Connector,
  /// A box with its pins by side, in groups.
  Box { left: [[Pin]] = [], right: [[Pin]] = [], top: [[Pin]] = [], bottom: [[Pin]] = [] },
  Ground, Supply,
  Custom(module(kind: symbol)),
}

/// The standard whose signs the drawings of the standard symbols follow: ANSI Y32.2 or IEC 60617. Where both have one sign
/// for a part, both draw it the same.
enum SymbolStyle { ansi, iec }

/// What `default Symbol(..)` says for the parts below: every part with a `symbol: Symbol` starts from it.
module SymbolDefaults(style: SymbolStyle = ansi) {}
enum Edge { left, right, top, bottom }

fact(schematic) struct Stroke { shape: Curve, width: Length, filled: Bool, pin: Option<String> }
fact(schematic) struct PinAnchor { name: String, at: Point, edge: Edge, lead: Length, also: [String] }

/// A line along `shape`; `filled` fills the area it encloses too, and `width: 0mm` leaves the line out. With `pin` it is
/// drawn only for a part that has the pin of that anchor.
fn stroke(shape: Curve, width: Length = 0.25mm, filled: Bool = false, pin: Option<String> = None) -> Stroke {
  Stroke { shape, width, filled, pin }
}
/// Where the pin `name` of the drawn part leaves the symbol, and to which side. A line of the length `lead` leads from there
/// into the drawing. `also` are other names a part may have for the pin.
fn pin_anchor(name: String, at: Point, edge: Edge, lead: Length = 2.54mm, also: [String] = []) -> PinAnchor {
  PinAnchor { name, at, edge, lead, also }
}
