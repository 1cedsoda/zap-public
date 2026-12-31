// What the sensor node is built with. `zap build` takes the context that `default_context` in `zap.toml` names.
use std::units::*
use std::build::*
use std::design::waive
use std::production::*
use std::fixture::*
use std::supply::*
use std::fab::{JlcpcbStandard2L, PcbwayStandard}
use std::parts::Ap2112k33TechPublic
use ./main::Main
use ./bench::NodeOnFixture

/// The base of the others: the bare design with the limits of the fab.
context Default {
  root: Main()
  target: JlcpcbStandard2L
  designators: Designators { print: scope(of: board, policy: path_order), assembly: same_as(print) }
  // The regulator that `main.zap` names was out of stock on 2026-12-16. The one of TECH PUBLIC on the same pins states only
  // typical values for its dropout and its own current.
  selection: Selection { unrated: [Ap2112k33TechPublic] }
  waive("lock.unrated", at: ldo, because: "its own current of typically 10 µA is nothing beside the 500 mA of a USB port")
  waive("assert.undecided", at: ldo, because: "1.03 V are left for a dropout of typically 0.32 V at 600 mA, and the board draws less")
}

/// Prototypes: JLCPCB makes the board and assembles its top side; the UART header is soldered by hand in the lab.
context Proto extends Default {
  quantity: 10 | 30
  plan_quantity: 10
  stages: [
    fab(Jlcpcb),
    smt(Jlcpcb, side: top, parts: all - [j_uart]),
    hand(InHouse, parts: [j_uart]),
  ]
  supply: [jlcpcb]
  // JLCPCB's economic assembly: basic and preferred parts load free, every other extended part costs a loading fee per
  // unique part (3.07 USD, JLCPCB's pricing on 2026-12-16).
  selection: Selection {
    distributors: [Jlcpcb], fees: { "jlcpcb.library=extended": 3.07USD }, unrated: [Ap2112k33TechPublic],
  }
}

/// A pilot run by two companies and ourselves, each with its own stock: PCBWay makes the boards, JLCPCB assembles them,
/// first from what we have bought into our account there, and we solder three parts by hand from our own shelf.
context Pilot extends Proto {
  target: PcbwayStandard
  supply: [shelf("lab-berlin"), jlcpcb_private("account-main"), jlcpcb]
  stages: [
    fab(Pcbway),
    smt(Jlcpcb, side: top, parts: all - [j_usb, j_uart, sensor]),
    hand(InHouse, parts: [j_usb, j_uart, sensor], stock: layers([shelf("lab-berlin")])),
  ]
}
/// Units that are read over USB only: the UART header is left out, and nothing is left to solder by hand.
context UsbOnly extends Proto {
  stages: [fab(Jlcpcb), smt(Jlcpcb, side: top)]
  override j_uart { fitted: false }
}

/// What the boards alone cost at each of the two fabs, to compare with their quotes.
context BoardsJlcpcb extends Default {
  quantity: 5 | 50 | 500
  stages: [fab(Jlcpcb)]
}
context BoardsPcbway extends BoardsJlcpcb {
  target: PcbwayStandard
  stages: [fab(Pcbway)]
}
/// Boards and assembly by PCBWay, with parts we send there; the header is left out as in `UsbOnly`.
context AllPcbway extends UsbOnly {
  target: PcbwayStandard
  quantity: 5 | 50 | 500
  stages: [fab(Pcbway), smt(Pcbway, side: top, stock: consigned)]
}

/// The fixture that tests the finished boards: a needle under each net that can be touched from below.
context Tester {
  root: Fixture(plan: needles(of: Main()))
  target: JlcpcbStandard2L
}
/// The two together, for the picture and for what is in each other's way.
context OnBench {
  root: NodeOnFixture()
  target: JlcpcbStandard2L
}
