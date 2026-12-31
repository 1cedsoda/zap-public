// The board as it is made, and a flat one of six rigid layers for the first bring-up. A context only selects one of the
// stackups that `Main` declares.
use std::fab::*
use ./main::{Main, MainStack}

/// Six layers around a flexible core, the sensor on the bent tail.
context Folded {
  root: Main(stack: RigidFlex)
  target: MulticbRigidFlex
}

/// The same circuit on one rigid board, which is cheaper and quicker to get.
context Flat {
  root: Main(stack: Rigid)
  target: JlcpcbHdi
}
