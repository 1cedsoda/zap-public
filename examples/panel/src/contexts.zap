// The sensor node in series, and with a second design on the same panel. `quantity` counts panels.
use std::units::*
use std::build::*
use std::production::*
use std::supply::*
use std::fab::{JlcpcbStandard2L, JlcpcbStandardAssembly}
use std::connector::PinHeader
use std::panel::Panel
use sensor_node::main::Main
use ./probe::Probe

/// The node alone, at most six on a panel: how they lie is the panel solver's. JLCPCB makes the panel and assembles its top side; the
/// headers are soldered by hand once the boards are broken apart. The assembler sees a number of its own for every part,
/// `A2-R5` for what is printed as `R5` on the second node.
context Series {
  root: Panel(of: [Main], most: 6)
  target: JlcpcbStandard2L
  quantity: 5 | 20
  plan_quantity: 5
  stages: [fab(Jlcpcb), smt(Jlcpcb, side: top, parts: all - PinHeader), hand(InHouse, parts: all & PinHeader)]
  supply: [jlcpcb]
  selection: Selection { distributors: [Jlcpcb], fees: { "jlcpcb.library=extended": 3.07USD } }
  designators: Designators {
    print: scope(of: board, policy: path_order),
    assembly: scope(of: panel, policy: prefix_board("{board}{copy}-{print}")),
  }
}
/// Two designs: a probe for each node.
context Kit extends Series { root: Panel(of: [Main, Probe], array: (2, 2)) }
/// The nodes side by side without a gap, broken apart at V-scores.
context Scored extends Series {
  root: Panel(of: [Main], array: (2, 3), by: score)
  // The economic service takes no V-scores.
  stages: [
    fab(Jlcpcb),
    smt(Jlcpcb, side: top, service: JlcpcbStandardAssembly, parts: all - PinHeader),
    hand(InHouse, parts: all & PinHeader),
  ]
}
