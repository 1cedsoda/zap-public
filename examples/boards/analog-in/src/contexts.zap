use std::units::*
use std::production::*
use std::supply::*
use std::fab::JlcpcbStandard2L
use std::package::*
use std::passive::{Capacitor, Resistor}
use std::mech::MountingHole
use std::connector::{PinHeader, PinHeader2}
use ./main::Main
use ./tlv9062::Tlv9062

/// Ten boards from JLCPCB, both sides assembled there, which takes a panel for a board under 70 mm; headers are soldered by hand.
context Series {
  root: Main()
  target: JlcpcbStandard2L
  quantity: 10
  supply: [jlcpcb]
  selection: Selection { distributors: [Jlcpcb], fees: { "jlcpcb.library=extended": 3.07USD } }
  stages: [
    fab(Jlcpcb, panel: provider),
    smt(Jlcpcb, side: bottom, parts: Capacitor where package == ChipCap(I0402)),
    smt(Jlcpcb, side: top, parts: all - (Capacitor where package == ChipCap(I0402)) - PinHeader - PinHeader2),
    hand(InHouse, parts: all - Capacitor - Resistor - Tlv9062 - MountingHole),
  ]
}
