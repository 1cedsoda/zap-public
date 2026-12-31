/// The rules of an assembler (spec section 12.9): the finished board against what the service of each stage takes
/// (`std::fab::AssemblyService`), and what makes a joint fail whoever solders it. An error is what the service refuses; what
/// it recommends, and what only may fail, is a warning.

use std::units::*
use std::check::*
use std::fab::{AssemblyService, FabProfile}
use std::i18n::{Text, tr}
use std::layers::Side
use std::layout::drc::{named, involved, others}

/// The parts a machine places.
fn placed(a: Assembly) -> [Instance] { a.top + a.bottom }

/// `assembly.pitch` and `assembly.chip`: parts too fine or too small for the machines.
check SmallParts(target: FabProfile, assembly: Assembly) for layout {
  for by in assembly.services {
    for s in fine_pitch(placed(assembly), leads: by.min_pitch, balls: by.min_ball_pitch) {
      finding(error, "assembly.pitch", at: involved(s), place: s.place,
        message: tr("assembly.pitch.message", a: named(s.items[0]), pitch: s.size, limit: s.limit, service: by.name),
        hint: tr("assembly.other_service"))
    }
    // A body is a little shorter than its name says.
    for s in small_chips(placed(assembly), below: 0.9 * by.min_chip) {
      finding(error, "assembly.chip", at: involved(s), place: s.place,
        message: tr("assembly.chip.message", a: named(s.items[0]), size: s.size, limit: by.min_chip, service: by.name),
        hint: tr("assembly.other_service"))
    }
  }
}

/// `assembly.sides`: parts on both sides for a service that assembles one, or on another side than their stage says.
check AssembledSides(target: FabProfile, assembly: Assembly) for layout {
  for by in assembly.services where not by.double_sided {
    for s in parts_on(placed(assembly), bottom) {
      if parts_on(placed(assembly), top).len > 0 {
        finding(error, "assembly.sides", at: s.items[0].of, place: s.place,
          message: tr("assembly.sides.message", service: by.name, a: named(s.items[0]), count: s.items.len),
          hint: tr("assembly.sides.hint"))
      }
    }
  }
  for s in parts_on(assembly.top, bottom) {
    finding(error, "assembly.sides", at: s.items[0].of, place: s.place,
      message: tr("assembly.sides.not_top", a: named(s.items[0]), count: s.items.len), hint: tr("assembly.sides.stage"))
  }
  for s in parts_on(assembly.bottom, top) {
    finding(error, "assembly.sides", at: s.items[0].of, place: s.place,
      message: tr("assembly.sides.not_bottom", a: named(s.items[0]), count: s.items.len), hint: tr("assembly.sides.stage"))
  }
}

/// A thickness is a name: a finished board of 1.6 mm may be a tenth more or less.
fn is_thinner(t: Length, limit: Option<Length>) -> Bool { match limit { Some(l) => t < 0.9 * l, None => false } }
fn is_thicker(t: Length, limit: Option<Length>) -> Bool { match limit { Some(l) => t > 1.1 * l, None => false } }
fn order_of(a: Assembly) -> [Int] { match a.boards { Some(n) => [n], None => [] } }
/// Whether an order is smaller or larger than the service takes.
fn is_refused(boards: Int, by: AssemblyService) -> Bool {
  boards < by.min_boards or match by.max_boards { Some(most) => boards > most, None => false }
}

/// `assembly.board`: a board the service does not take. In a panel of the provider a small one is large enough.
check AssembledBoard(target: FabProfile, assembly: Assembly) for layout {
  let b = finished_board()
  let short = min(b.width, b.height)
  let long = max(b.width, b.height)
  for by in assembly.services {
    if short < by.min_side and not assembly.in_panel {
      finding(error, "assembly.board", at: b.of,
        message: tr("assembly.board.small", width: b.width, height: b.height, limit: by.min_side, service: by.name),
        hint: tr("assembly.panel"))
    }
    if short > by.max_short or long > by.max_long {
      finding(error, "assembly.board", at: b.of,
        message: tr("assembly.board.large",
          width: b.width, height: b.height, short: by.max_short, long: by.max_long, service: by.name))
    }
    if is_thinner(b.thickness, by.min_thickness) or is_thicker(b.thickness, by.max_thickness) {
      finding(error, "assembly.board", at: b.of,
        message: tr("assembly.board.thickness", thickness: b.thickness, service: by.name),
        hint: tr("assembly.other_service"))
    }
    if by.copper_layers.len > 0 and not by.copper_layers.contains(b.copper_layers) {
      finding(error, "assembly.board", at: b.of,
        message: tr("assembly.board.layers", layers: b.copper_layers, service: by.name),
        hint: tr("assembly.other_service"))
    }
    if b.scores > 0 and not by.v_scores {
      finding(error, "assembly.board", at: b.of,
        message: tr("assembly.board.scores", service: by.name), hint: tr("assembly.board.scores_hint"))
    }
    for boards in order_of(assembly) where is_refused(boards, by) {
      finding(error, "assembly.board", at: b.of,
        message: tr("assembly.board.count", count: boards, service: by.name), hint: tr("assembly.board.count_hint"))
    }
  }
}

/// `assembly.fiducials`: the marks the camera of the machine finds the board by.
check Fiducials(target: FabProfile, assembly: Assembly) for layout {
  for by in assembly.services where by.fiducials > 0 and not assembly.in_panel {
    for side in [top, bottom] where parts_on(placed(assembly), side).len > 0 {
      let seen = fiducials(side).filter((s) => s.size >= by.fiducial_to_edge)
      if seen.len < by.fiducials {
        finding(error, "assembly.fiducials", at: finished_board().of,
          message: tr("assembly.fiducials.message",
            count: seen.len, side: if side == top then tr("assembly.top") else tr("assembly.bottom"),
            needed: by.fiducials, edge: by.fiducial_to_edge, service: by.name),
          hint: tr("assembly.panel"))
      }
    }
  }
}

/// `assembly.spacing`: parts closer than recommended, by body and lands.
check PartSpacing(target: FabProfile, assembly: Assembly) for layout {
  for by in assembly.services {
    for g in by.part_gaps {
      for s in part_gaps(placed(assembly), of: g.of, to: g.to, below: g.gap) {
        finding(warning, "assembly.spacing", at: involved(s), place: s.place, labels: others(s),
          message: tr("assembly.spacing.message",
            a: named(s.items[0]), b: named(s.items[1]), gap: s.size, limit: s.limit, service: by.name))
      }
    }
  }
}

/// `assembly.edge` and `assembly.break_line`. A board out of a panel is broken off along its edge, which bends it: a
/// ceramic capacitor there cracks. A part that reaches over the edge or ends at it is meant to.
check AssembledEdge(target: FabProfile, assembly: Assembly) for layout {
  for by in assembly.services {
    if assembly.in_panel or finished_board().break_lines > 0 {
      for s in parts_at_edge(placed(assembly) + assembly.others, below: by.part_to_break) {
        finding(warning, "assembly.break_line", at: involved(s), place: s.place,
          message: tr("assembly.break_line.message", a: named(s.items[0]), gap: s.size, limit: s.limit))
      }
      for s in copper_at_edge(by.copper_to_break) where s.items[0].kind != pad {
        finding(warning, "assembly.break_line", at: involved(s), place: s.place,
          message: tr("assembly.break_line.message", a: named(s.items[0]), gap: s.size, limit: s.limit))
      }
    } else {
      for s in parts_at_edge(placed(assembly), below: by.part_to_edge) {
        finding(warning, "assembly.edge", at: involved(s), place: s.place,
          message: tr("assembly.edge.message", a: named(s.items[0]), gap: s.size, limit: s.limit))
      }
    }
  }
}

/// `assembly.stencil`: an opening gives its paste only where its area is large against its walls (IPC-7525).
check StencilOpenings(target: FabProfile, assembly: Assembly) for layout {
  for by in assembly.services {
    for s in thin_apertures(placed(assembly), stencil: by.stencil, ratio: by.min_area_ratio) {
      finding(warning, "assembly.stencil", at: involved(s), place: s.place,
        message: tr("assembly.stencil.message", a: named(s.items[0]), thickest: s.size, stencil: s.limit, service: by.name),
        hint: tr("assembly.stencil.hint"))
    }
  }
}

/// `assembly.tombstone`: of two lands the one in much copper melts its paste later, and the other end pulls a small part
/// up. `solid` is the share of the edge of a land that copper leaves it by; three quarters is what a land in a plane has,
/// and no published limit.
check Tombstones(target: FabProfile, assembly: Assembly, longest: Length = 1.7mm, solid: Ratio = 0.75) for layout {
  for s in unlike_lands(placed(assembly), up_to: longest, solid: solid) {
    finding(warning, "assembly.tombstone", at: s.items[0].of, place: s.place,
      message: tr("assembly.tombstone.message", a: named(s.items[0]), b: named(s.items[1])),
      hint: tr("assembly.tombstone.hint"))
  }
}

/// `assembly.thermal`: a plane leads the heat away from the lead of a part in a hole, and the solder does not rise in it.
/// An area as large as a square of `plane` is one.
check ThermalReliefs(target: FabProfile, assembly: Assembly, plane: Length = 10mm, solid: Ratio = 0.75) for layout {
  for s in solid_holes(placed(assembly) + assembly.others, plane: plane, solid: solid) {
    finding(warning, "assembly.thermal", at: s.items[0].of, place: s.place,
      message: tr("assembly.thermal.message", a: named(s.items[0]), count: s.count),
      hint: tr("assembly.thermal.hint"))
  }
}

/// `assembly.via_in_pad`: what `via.in_pad` does not see, a hole that cuts into the edge of a land, and one in the wide land
/// under a package that is larger than `drill`, so that the solder runs through.
check OpenViasInLands(target: FabProfile, assembly: Assembly, drill: Length = 0.3mm) for layout {
  for s in open_vias(placed(assembly), drill: drill) {
    let land = s.items.filter((i) => i.kind == pad)[0]
    finding(warning, "assembly.via_in_pad", at: land.of, place: s.place, labels: others(s),
      message: tr("assembly.via_in_pad.message", a: named(land), drill: s.size),
      hint: tr("assembly.via_in_pad.hint"))
  }
}
