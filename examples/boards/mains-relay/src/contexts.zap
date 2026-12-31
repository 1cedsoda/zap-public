use std::units::*
use std::production::*
use std::supply::*
use std::insulation::*
use std::fab::JlcpcbStandard2L
use ./main::Main

/// Ten boards from JLCPCB, the small parts of the low-voltage side assembled there; everything with leads is soldered by hand.
context Series {
  root: Main()
  target: JlcpcbStandard2L
  // Inside a case, on common FR4.
  environment: Environment { pollution: degree_2, altitude: 2000m, material: group_iiia, coating: solder_mask }
  quantity: 10
  supply: [jlcpcb]
  selection: Selection { distributors: [Jlcpcb], fees: { "jlcpcb.library=extended": 3.07USD } }
  stages: [
    fab(Jlcpcb),
    smt(Jlcpcb, side: top, parts: all - [j_mains, j_load, fuse, surge, supply, relay, j_logic]),
    hand(InHouse, parts: [j_mains, j_load, fuse, surge, supply, relay, j_logic]),
  ]
}
