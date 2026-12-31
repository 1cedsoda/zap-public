use std::units::*
use std::production::*
use std::supply::*
use std::fab::JlcpcbStandard4L
use ./main::Main

/// Ten boards from JLCPCB, the top side assembled there; the header is soldered by hand.
context Series {
  root: Main()
  target: JlcpcbStandard4L
  quantity: 10
  supply: [jlcpcb]
  selection: Selection { distributors: [Jlcpcb], fees: { "jlcpcb.library=extended": 3.07USD } }
  stages: [
    fab(Jlcpcb),
    smt(Jlcpcb, side: top, parts: all - [j_debug]),
    hand(InHouse, parts: [j_debug]),
  ]
}
