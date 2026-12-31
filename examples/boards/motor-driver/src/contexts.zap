use std::units::*
use std::production::*
use std::supply::*
use std::fab::JlcpcbStandard2L
use ./main::Main

/// Ten boards from JLCPCB, the top side assembled there; the terminals and the header are soldered by hand.
context Series {
  root: Main()
  target: JlcpcbStandard2L
  quantity: 10
  supply: [jlcpcb]
  selection: Selection { distributors: [Jlcpcb], fees: { "jlcpcb.library=extended": 3.07USD } }
  stages: [
    fab(Jlcpcb),
    smt(Jlcpcb, side: top, parts: all - [j_supply, j_logic, ch[0].j_motor, ch[1].j_motor]),
    hand(InHouse, parts: [j_supply, j_logic, ch[0].j_motor, ch[1].j_motor]),
  ]
}
