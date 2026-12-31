/// The marks of ground and of a supply.

use std::units::*
use std::geometry::*
use std::symbol::*
use std::symbol::lines::*

/// A line across the lead, in thousandths of a square; `half` is half its length.
fn level(y: Ratio, half: Ratio) -> Stroke {
  drawn([(-square * half / 1000, square * y / 1000), (square * half / 1000, square * y / 1000)])
}

/// Three bars below its pin.
symbol GroundSymbol(pins: [String] = ["gnd"]) -> [schematic] {
  let bars = [level(-1000, 850), level(-1300, 563), level(-1600, 282)]
  pin_anchor(pins[0], at: origin, edge: top, lead: square)
}
/// A bar above its pin.
symbol SupplySymbol(pins: [String] = ["vcc"]) -> [schematic] {
  level(1000, 850)
  pin_anchor(pins[0], at: origin, edge: bottom, lead: square)
}
