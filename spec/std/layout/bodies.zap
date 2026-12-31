/// Bodies in space (spec section 14.4): what stands in the way of what, in every fold state of the board.

use std::units::*
use std::check::*
use std::fab::FabProfile
use std::i18n::{Text, tr}
use std::layout::drc::{named, involved, others}

/// `mech.collision`: parts against each other and against an enclosure, and the board against both.
check Collisions(target: FabProfile) for layout {
  for s in body_collisions() {
    if s.states == "" {
      finding(error, "mech.collision", at: involved(s), place: s.place, labels: others(s),
        message: tr("mech.collision.message", a: named(s.items[0]), b: named(s.items[1])),
        hint: tr("mech.collision.hint"))
    } else {
      finding(error, "mech.collision", at: involved(s), place: s.place, labels: others(s),
        message: tr("mech.collision.folded", a: named(s.items[0]), b: named(s.items[1]), states: s.states),
        hint: tr("mech.collision.hint"))
    }
  }
}

/// `layout.relation` for a `clearance` that the mechanics state.
check BodyClearances(target: FabProfile) for layout {
  for s in body_gaps() {
    if s.states == "" {
      finding(error, "layout.relation", at: s.items[2].of, place: s.place,
        labels: [(s.items[0].of, named(s.items[0])), (s.items[1].of, named(s.items[1]))],
        message: tr("mech.gap.message", a: named(s.items[0]), b: named(s.items[1]), gap: s.size, limit: s.limit))
    } else {
      finding(error, "layout.relation", at: s.items[2].of, place: s.place,
        labels: [(s.items[0].of, named(s.items[0])), (s.items[1].of, named(s.items[1]))],
        message: tr("mech.gap.folded", a: named(s.items[0]), b: named(s.items[1]), gap: s.size, limit: s.limit, states: s.states))
    }
  }
}

/// `layout.keepout` for a part that is higher than a `keepin` allows.
check Heights(target: FabProfile) for layout {
  for s in tall_parts() {
    finding(error, "layout.keepout", at: s.items[0].of, place: s.place,
      labels: [(s.items[1].of, tr("layout.keepout.keepin"))],
      message: tr("layout.keepout.height", a: named(s.items[0]), size: s.size, limit: s.limit))
  }
}
