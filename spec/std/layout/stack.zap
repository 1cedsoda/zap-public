/// The rules of the stackups (spec section 12.6): regions, vias and bends of the finished board against what their
/// lamination allows and the process of the fab makes (`FabProfile.process`).

use std::units::*
use std::check::*
use std::fab::FabProfile
use std::i18n::{Text, tr}
use std::layout::drc::{named, involved}

fn told(s: Spot) -> Text { tr("stack.fault", a: named(s.items[0]), detail: s.detail) }
fn limit_of(s: Spot) -> Option<Text> {
  match s.source {
    Some(text) => Some(tr("stack.limit", limit: text)),
    None => None,
  }
}

/// `via.kind`, `via.span`: a via no step of the lamination leaves, or one this fab does not make.
check ViaSpans(target: FabProfile) for layout {
  for s in stack_faults(via_kind) {
    finding(error, "via.kind", at: involved(s), place: s.place, message: told(s), hint: limit_of(s))
  }
  for s in stack_faults(via_span) {
    finding(error, "via.span", at: involved(s), place: s.place, message: told(s), hint: limit_of(s))
  }
}

/// `via.drill`, `via.ring`, `via.aspect`: the hole of each kind of via.
check ViaHoles(target: FabProfile) for layout {
  for s in stack_faults(via_drill) {
    finding(error, "via.drill", at: involved(s), place: s.place, message: told(s), hint: limit_of(s))
  }
  for s in stack_faults(via_ring) {
    finding(error, "via.ring", at: involved(s), place: s.place, message: told(s), hint: limit_of(s))
  }
  for s in stack_faults(via_aspect) {
    finding(error, "via.aspect", at: involved(s), place: s.place, message: told(s), hint: limit_of(s))
  }
}

/// `via.in_pad`: an open via in a pad draws the solder in. In a pad wider than 1 mm it is taken for a thermal via.
check ViaInPad(target: FabProfile) for layout {
  for s in stack_faults(via_in_pad) {
    finding(error, "via.in_pad", at: involved(s), place: s.place, message: told(s), hint: limit_of(s))
  }
}

/// `via.backdrill`: a second drill that takes nothing away, or leaves more than the stated stub.
check Backdrills(target: FabProfile) for layout {
  for s in stack_faults(via_backdrill) {
    finding(error, "via.backdrill", at: involved(s), place: s.place, message: told(s), hint: limit_of(s))
  }
}

/// `via.stacking`, `via.spacing`: vias on and beside each other.
check ViaStacks(target: FabProfile) for layout {
  for s in stack_faults(via_stacking) {
    finding(error, "via.stacking", at: involved(s), place: s.place, message: told(s), hint: limit_of(s))
  }
  for s in stack_faults(via_spacing) {
    finding(error, "via.spacing", at: involved(s), place: s.place, message: told(s), hint: limit_of(s))
  }
}

/// `layer.region`, `fab.stackup`, `fab.stiffener`: copper where a region has no such layer, and regions the fab does not
/// make.
check Regions(target: FabProfile) for layout {
  for s in stack_faults(layer_region) {
    finding(error, "layer.region", at: involved(s), place: s.place, message: told(s), hint: limit_of(s))
  }
  for s in stack_faults(stackup) {
    finding(error, "fab.stackup", at: involved(s), place: s.place, message: told(s), hint: limit_of(s))
  }
  for s in stack_faults(stiffener) {
    finding(error, "fab.stiffener", at: involved(s), place: s.place, message: told(s), hint: limit_of(s))
  }
}

/// `bend.radius`, `bend.keepout`: how tight a flexible part is bent, and vias, pads and stiffeners in the way.
check Bends(target: FabProfile) for layout {
  for s in stack_faults(bend_radius) {
    finding(error, "bend.radius", at: involved(s), place: s.place, message: told(s), hint: limit_of(s))
  }
  for s in stack_faults(bend_keepout) {
    finding(error, "bend.keepout", at: involved(s), place: s.place, message: told(s), hint: limit_of(s))
  }
}
