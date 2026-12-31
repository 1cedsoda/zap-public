/// The design rules (spec section 12.6): the finished board against what the fab of the context makes. The functions of
/// `std::check` say where on the board a limit is not kept; the rules here say which limit, and what that means.

use std::units::*
use std::check::*
use std::fab::FabProfile
use std::i18n::{Text, tr}

/// Something on the board in words.
fn named(i: Item) -> Text {
  match i.kind {
    pad => tr("drc.item.pad", number: i.name, part: i.of, name: i.on),
    track => tr("drc.item.track", name: i.on),
    area => tr("drc.item.area", name: i.on),
    via => tr("drc.item.via", name: i.on),
    part => tr("drc.item.part", part: i.of),
    marking => tr("drc.item.marking"),
    region => tr("drc.item.region"),
    bend => tr("drc.item.bend"),
    statement => tr("drc.item.statement"),
    body => tr("drc.item.part", part: i.of),
    board => tr("drc.item.board"),
  }
}

/// All that is involved, the thing at fault first.
fn involved(s: Spot) -> [Subject] { s.items.map((i) => i.of) }
/// What else is involved, as labels.
fn others(s: Spot) -> [(Subject, Text)] { s.items.filter((i) => i.of != s.items[0].of).map((i) => (i.of, named(i))) }

/// `drc.clearance` and `drc.short`.
check CopperGaps(target: FabProfile) for layout {
  for s in copper_gaps(target.min_clearance) {
    if s.overlap {
      finding(error, "drc.short", at: involved(s), place: s.place, labels: others(s),
        message: tr("drc.short.message", a: named(s.items[0]), b: named(s.items[1])),
        hint: tr("drc.short.hint"))
    } else {
      finding(error, "drc.clearance", at: involved(s), place: s.place, labels: others(s),
        message: tr("drc.clearance.message", a: named(s.items[0]), b: named(s.items[1]), gap: s.size, limit: s.limit),
        hint: tr("drc.clearance.hint"))
    }
  }
}

/// `drc.copper_gap`: a gap that is drawn within one net, and that the fab does not etch.
check CopperSlits(target: FabProfile) for layout {
  for s in copper_slits(target.min_clearance) {
    if s.items.len > 1 {
      finding(warning, "drc.copper_gap", at: involved(s), place: s.place, labels: others(s),
        message: tr("drc.copper_gap.between", a: named(s.items[0]), b: named(s.items[1]), gap: s.size, limit: s.limit),
        hint: tr("drc.copper_gap.hint"))
    } else {
      finding(warning, "drc.copper_gap", at: involved(s), place: s.place,
        message: tr("drc.copper_gap.within", a: named(s.items[0]), gap: s.size, limit: s.limit), hint: tr("drc.copper_gap.hint"))
    }
  }
}

/// `drc.track_width`: tracks, and necks and strips of areas.
check CopperWidth(target: FabProfile) for layout {
  for s in narrow_copper(target.min_track) {
    if s.items[0].kind == track {
      finding(error, "drc.track_width", at: involved(s), place: s.place,
        message: tr("drc.track_width.message", a: named(s.items[0]), width: s.size, limit: s.limit))
    } else {
      finding(error, "drc.track_width", at: involved(s), place: s.place,
        message: tr("drc.track_width.area", a: named(s.items[0]), limit: s.limit))
    }
  }
}

/// A limit for vias; none where the process has limits for each kind of them (`std::layout::stack`).
fn for_vias(target: FabProfile, limit: Length) -> Length { match target.process { standard => limit, _ => 0mm } }

/// `drc.drill`, `drc.annular_ring` and `drc.via`.
check Holes(target: FabProfile) for layout {
  for s in small_holes(pads: target.min_drill, vias: for_vias(target, target.min_via_drill)) {
    finding(error, "drc.drill", at: involved(s), place: s.place,
      message: tr("drc.drill.message", a: named(s.items[0]), size: s.size, limit: s.limit))
  }
  for s in thin_rings(pads: target.min_annular_ring, vias: for_vias(target, target.min_via_annular_ring)) {
    finding(error, "drc.annular_ring", at: involved(s), place: s.place,
      message: tr("drc.annular_ring.message", a: named(s.items[0]), size: s.size, limit: s.limit))
  }
  for s in ringless_vias() {
    finding(error, "drc.via", at: involved(s), place: s.place,
      message: tr("drc.via.ring", a: named(s.items[0]), size: s.size, limit: s.limit))
  }
  for s in one_layer_vias() {
    finding(error, "drc.via", at: involved(s), place: s.place,
      message: tr("drc.via.layers", a: named(s.items[0])))
  }
}

/// `drc.hole_to_hole`: two vias of one net may come closer.
check HoleGaps(target: FabProfile) for layout {
  for s in hole_gaps(target.min_hole_to_hole, vias: target.min_via_hole_to_hole) {
    if target.process == standard or s.items[0].kind != via or s.items[1].kind != via {
      finding(error, "drc.hole_to_hole", at: involved(s), place: s.place, labels: others(s),
        message: tr("drc.hole_to_hole.message", a: named(s.items[0]), b: named(s.items[1]), gap: s.size, limit: s.limit))
    }
  }
}

/// What to do about something outside the board. If all parts are, the outline lies elsewhere than meant: said once.
fn onto_the_board(s: Spot, first: Spot) -> Text {
  let all = s.count == 0 and first.items[0].kind == part and s.items[0].of == first.items[0].of
  if all then tr("drc.outside.all") else tr("drc.outside.hint")
}

/// `drc.outside`: a part, or copper of a statement, that is not on the board.
check OutsideBoard(target: FabProfile) for layout {
  let found = outside_board()
  for s in found {
    if s.overlap {
      finding(error, "drc.outside", at: involved(s), place: s.place,
        message: tr("drc.outside.partly", a: named(s.items[0])), hint: onto_the_board(s, found[0]))
    } else {
      finding(error, "drc.outside", at: involved(s), place: s.place,
        message: tr("drc.outside.message", a: named(s.items[0])), hint: onto_the_board(s, found[0]))
    }
  }
}

/// `drc.edge_clearance`: copper near the edge of the board.
check EdgeGaps(target: FabProfile) for layout {
  for s in edge_gaps(target.min_edge_clearance) {
    finding(error, "drc.edge_clearance", at: involved(s), place: s.place,
      message: tr("drc.edge_clearance.message", a: named(s.items[0]), limit: s.limit))
  }
}

/// `drc.mask_sliver`: the fab removes a dam that is too narrow, and the pads share an opening.
check MaskGaps(target: FabProfile) for layout {
  for s in mask_gaps(target.min_mask_sliver) {
    finding(warning, "drc.mask_sliver", at: involved(s), place: s.place, labels: others(s),
      message: tr("drc.mask_sliver.message", a: named(s.items[0]), b: named(s.items[1]), gap: s.size, limit: s.limit))
  }
  for s in mask_slits(target.min_mask_sliver) {
    if s.items.len > 1 {
      finding(warning, "drc.mask_sliver", at: involved(s), place: s.place, labels: others(s),
        message: tr("drc.mask_sliver.between", a: named(s.items[0]), b: named(s.items[1]), gap: s.size, limit: s.limit))
    } else {
      finding(warning, "drc.mask_sliver", at: involved(s), place: s.place,
        message: tr("drc.mask_sliver.within", a: named(s.items[0]), gap: s.size, limit: s.limit))
    }
  }
}

/// `drc.silk_width`, `drc.silk_gap` and `drc.silk_over_pad`: what the fab does not print, closes or clips.
check Silkscreen(target: FabProfile) for layout {
  for s in thin_silk(target.min_silk_width) {
    finding(warning, "drc.silk_width", at: involved(s), place: s.place,
      message: tr("drc.silk_width.message", a: named(s.items[0]), limit: s.limit))
  }
  for s in silk_slits(target.min_silk_gap) {
    finding(warning, "drc.silk_gap", at: involved(s), place: s.place,
      message: tr("drc.silk_gap.message", a: named(s.items[0]), gap: s.size, limit: s.limit))
  }
  for s in silk_on_mask(target.min_silk_to_pad) {
    finding(warning, "drc.silk_over_pad", at: involved(s), place: s.place,
      message: tr("drc.silk_over_pad.message", a: named(s.items[0]), limit: s.limit))
  }
}

fn room(s: Spot) -> Option<Text> {
  match s.source {
    Some(part) => Some(tr("drc.courtyard_overlap.room", part: part, place: s.detail)),
    None => None,
  }
}

/// `drc.courtyard_overlap`
check Courtyards(target: FabProfile) for layout {
  for s in courtyard_overlaps() {
    finding(error, "drc.courtyard_overlap", at: involved(s), place: s.place, labels: others(s),
      message: tr("drc.courtyard_overlap.message", a: named(s.items[0]), b: named(s.items[1])), hint: room(s))
  }
}

/// `drc.unrouted` and `drc.dangling`.
check Connections(target: FabProfile) for layout {
  for s in open_nets() {
    finding(warning, "drc.unrouted", at: s.items[0].net, place: s.place,
      message: tr("drc.unrouted.message", name: s.items[0].on, pins: s.items.len, pieces: s.count))
  }
  for s in loose_ends() {
    if s.items[0].kind == via {
      finding(warning, "drc.dangling", at: involved(s), place: s.place,
        message: tr("drc.dangling.via", name: s.items[0].on))
    } else {
      finding(warning, "drc.dangling", at: involved(s), place: s.place,
        message: tr("drc.dangling.message", name: s.items[0].on))
    }
  }
}

/// `drc.island`: copper that no pad is on floats, whatever net its statement names.
check FloatingCopper(target: FabProfile) for layout {
  for s in islands() {
    finding(warning, "drc.island", at: involved(s), place: s.place, message: tr("drc.island.message", name: s.items[0].on))
  }
}
/// `drc.hole_clearance`: the fab takes copper off around a hole without copper, and with it what a track is there for. A
/// part's own pads lie as its maker draws them, some closer to its pegs than a fab says; there only a strip of a pad goes.
check HoleCopper(target: FabProfile) for layout {
  for s in hole_copper(target.min_hole_to_copper) {
    let copper = s.items.filter((i) => i.kind != part)[0]
    let holes = s.items.filter((i) => i.kind == part)[0]
    let text = tr("drc.hole_clearance.copper", a: named(copper), b: named(holes), gap: s.size, limit: s.limit)
    if copper.kind == pad and copper.of == holes.of {
      finding(info, "drc.hole_clearance", at: holes.of, place: s.place, message: text, hint: tr("drc.hole_clearance.own"))
    } else {
      finding(error, "drc.hole_clearance", at: [copper.of, holes.of], place: s.place, labels: [(holes.of, named(holes))],
        message: text)
    }
  }
}

/// `board.zone_empty`: a zone of which nothing is left. `drc.hole_clearance`: a zone is poured around the holes of its
/// board, but those a tab of a panel breaks at come later.
check Pours(target: FabProfile) for layout {
  for s in empty_zones() { finding(warning, "board.zone_empty", at: involved(s)) }
  for s in pour_gaps(target.min_hole_to_copper) {
    // The zone is at fault, though the panel states the holes nearer to the root.
    let zone = s.items.filter((i) => i.kind == area)[0]
    let holes = s.items.filter((i) => i.kind == part)[0]
    finding(warning, "drc.hole_clearance", at: [zone.of, holes.of], place: s.place, labels: [(holes.of, named(holes))],
      message: tr("drc.hole_clearance.message", a: named(zone), b: named(holes), gap: s.size, limit: s.limit),
      hint: tr("drc.hole_clearance.hint"))
  }
}

fn quantity_of(what: Option<StatedKind>) -> Text {
  match what {
    Some(w) => match w {
      track_width => tr("drc.stated.track_width"),
      clearance => tr("drc.stated.clearance"),
      bundle_spacing => tr("drc.stated.bundle_spacing"),
      zone_clearance => tr("drc.stated.zone_clearance"),
      drill => tr("drc.stated.drill"),
    },
    None => tr("drc.item.statement"),
  }
}

/// `drc.below_target`: a statement that asks for less than the fab makes.
check StatedLimits(target: FabProfile) for layout {
  for s in stated_below(width: target.min_track, clearance: target.min_clearance, drill: target.min_via_drill) {
    finding(error, "drc.below_target", at: involved(s), place: s.place,
      message: tr("drc.below_target.message", what: quantity_of(s.what), value: s.size, limit: s.limit))
  }
}
