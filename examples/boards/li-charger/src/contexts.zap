use std::units::*
use std::production::*
use std::supply::*
use std::fab::JlcpcbStandard2L
use ./main::Main

/// Ten boards from JLCPCB, the top side assembled there; the terminal of the load is soldered by hand.
context Series {
  root: Main()
  target: JlcpcbStandard2L
  quantity: 10
  supply: [jlcpcb]
  selection: Selection { distributors: [Jlcpcb], fees: { "jlcpcb.library=extended": 3.07USD } }
  stages: [
    fab(Jlcpcb),
    smt(Jlcpcb, side: top, parts: all - [j_load]),
    hand(InHouse, parts: [j_load]),
  ]
}
