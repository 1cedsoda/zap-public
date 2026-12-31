/// Which `symbol` module draws a part.

use std::symbol::*
use std::symbol::active::*
use std::symbol::passive::*
use std::symbol::rail::*

let anodes = ["a", "anode", "p", "pos", "plus", "+"]
let cathodes = ["k", "c", "cathode", "n", "neg", "minus", "-"]

/// The pins of a part with as many as `usual`, else `usual`: then the part does not fit its drawing.
fn fitting(pins: [String], usual: [String]) -> [String] { if pins.len == usual.len then pins else usual }

/// The two pins of a polarized part, the anode first.
fn polarized(pins: [String], usual: [String]) -> [String] {
  let two = fitting(pins, usual)
  if cathodes.contains(two[0]) or (anodes.contains(two[1]) and not anodes.contains(two[0])) then [two[1], two[0]] else two
}

/// The drawing of a part with `pins`, in path order. `compact` draws a part of two pins narrower. `None` where the drawing
/// follows from the pins and their texts: boxes, connectors and what is not stated.
fn drawing(
  of: Symbol,
  pins: [String] = [],
  compact: Bool = false,
  style: SymbolStyle = ansi,
) -> Option<module(kind: symbol)> {
  let plain = fitting(pins, ["a", "b"])
  let diode = polarized(pins, ["anode", "cathode"])
  match of {
    Resistor => ResistorSymbol(pins: plain, compact: compact, style: style),
    Capacitor => CapacitorSymbol(pins: plain, compact: compact),
    PolarizedCapacitor => PolarizedCapacitorSymbol(pins: polarized(pins, ["pos", "neg"]), compact: compact, style: style),
    Inductor => InductorSymbol(pins: plain, compact: compact),
    Ferrite => FerriteSymbol(pins: plain, compact: compact),
    Diode => DiodeSymbol(pins: diode, compact: compact, style: style),
    Schottky => DiodeSymbol(kind: Schottky, pins: diode, compact: compact, style: style),
    Zener => DiodeSymbol(kind: Zener, pins: diode, compact: compact, style: style),
    Tvs => DiodeSymbol(kind: Tvs, pins: diode, compact: compact, style: style),
    Led => DiodeSymbol(kind: Led, pins: diode, compact: compact, style: style),
    Crystal => CrystalSymbol(pins: plain, compact: compact),
    CrystalCase => CrystalCaseSymbol(),
    Npn => BipolarSymbol(),
    Pnp => BipolarSymbol(pnp: true),
    Nmos => MosfetSymbol(),
    Pmos => MosfetSymbol(p_channel: true),
    OpAmp { units: _ } => OpAmpSymbol(style: style),
    Ground => GroundSymbol(pins: fitting(pins, ["gnd"])),
    Supply => SupplySymbol(pins: fitting(pins, ["vcc"])),
    Custom(m) => m,
    _ => None,
  }
}
