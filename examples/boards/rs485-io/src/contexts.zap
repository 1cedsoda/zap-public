use std::units::*
use std::production::*
use std::supply::*
use std::fab::JlcpcbStandard2L
use std::connector::PinHeader
use shop::parts::Wj500v
use ./main::Main

/// Ten boards from JLCPCB, the top side assembled there; terminals and headers are soldered by hand.
context Series {
  root: Main()
  target: JlcpcbStandard2L
  quantity: 10
  supply: [jlcpcb]
  selection: Selection { distributors: [Jlcpcb], fees: { "jlcpcb.library=extended": 3.07USD } }
  stages: [
    fab(Jlcpcb),
    smt(Jlcpcb, side: top, parts: all - Wj500v - PinHeader),
    hand(InHouse, parts: [j_power, j_bus, j_term, j_in, j_debug]),
  ]
}
