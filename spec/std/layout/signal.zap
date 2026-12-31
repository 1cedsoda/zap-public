/// The rules of signals and supplies (spec section 12.8). What is fast is asked for a reference plane without saying so;
/// everything else follows from a statement of `std::si`, a relation of tracks or a requirement of a net. An impedance and
/// a delay are ranges, as wide as their model is uncertain: a rule speaks only when the whole range misses the limit.

use std::units::*
use std::electrical::*
use std::check::*
use std::si::*
use std::relations::{Relation, Bound}
use std::fab::FabProfile
use std::passive::Capacitor
use std::i18n::{Text, tr}
use std::layout::drc::{named, involved, others}

/// So much of a net may miss its impedance, whichever is more: the ends, where a pair opens towards its pads, and the
/// bends that match its halves.
let SHORT_LINE = 3mm
let SHORT_SHARE = 10%

fn is_off(z: Impedance, want: Impedance) -> Bool { z.max < want.min or z.min > want.max }

/// The longest of the lines of a net that miss an impedance, if they are more than its ends.
fn misses(n: Conn, want: Impedance) -> [Stretch] {
  let lines = stretches(n)
  let off = lines.filter((s) => s.known and is_off(s.impedance, want))
  let lengths = off.map((s) => s.length)
  let short = [SHORT_LINE, SHORT_SHARE * lines.map((s) => s.length).sum()].max()
  off.filter((s) => lengths.sum() > short and s.length == lengths.max())
}

fn wrong_line(n: Conn, want: Impedance, stated: Subject, s: Stretch) -> Finding {
  finding(warning, "si.impedance", at: stated, place: s.place, labels: [(n, tr("si.here", name: n))],
    message: tr("si.impedance.message", name: n, impedance: s.impedance, want: want, width: s.width, length: s.length),
    hint: tr("si.impedance.hint"))
}

/// `si.impedance`: a line whose impedance is not that of its profile, or not what a pin requires.
check Impedances(target: FabProfile) for layout {
  for p in profiled() {
    for s in misses(p.net, p.impedance) { wrong_line(p.net, p.impedance, p.stated, s) }
  }
  for r in required("impedance") {
    for s in misses(r.point, r.set) { wrong_line(net_of(r.point), r.set, r.point, s) }
  }
}

fn too_long(at: Subject, r: Reach, max: Length) -> Finding {
  finding(error, "si.length", at: at, place: r.place, labels: [(r.of, tr("si.here", name: r.name))],
    message: tr("si.length.message", name: r.name, length: r.length, max: max))
}

fn too_many_vias(at: Subject, r: Reach, max: Int) -> Finding {
  finding(error, "si.vias", at: at, place: r.place, labels: [(r.of, tr("si.here", name: r.name))],
    message: tr("si.vias.message", name: r.name, vias: r.vias, max: max))
}

/// `si.length`, `si.delay` and `si.vias`: limits of single signals.
check Limits(target: FabProfile) for layout {
  let lengths: Set<LengthLimit> = all
  for l in lengths {
    for r in reaches(l) where r.length > l.max { too_long(l, r, l.max) }
  }
  for q in required("length") {
    for r in reaches(net_of(q.point)) where r.length > q.set.max { too_long(q.point, r, q.set.max) }
  }
  let delays: Set<DelayLimit> = all
  for l in delays {
    for r in reaches(l) where r.delay.min > l.max {
      finding(error, "si.delay", at: l, place: r.place, labels: [(r.of, tr("si.here", name: r.name))],
        message: tr("si.delay.message", name: r.name, delay: r.delay, max: l.max))
    }
  }
}

/// What a relation admits.
fn most(b: Bound) -> Any { match b.max { Some(m) => m, None => 0 } }
fn keeps(x: Length, b: Bound) -> Bool {
  let exact = match b.eq { Some(v) => x in v, None => true }
  let long = match b.min { Some(v) => x >= v, None => true }
  let short = match b.max { Some(v) => x <= v, None => true }
  exact and long and short
}

/// `si.length` and `si.vias` of single tracks: `path_length` and `max_vias`.
check TrackLimits(target: FabProfile) for layout {
  let stated: Set<Relation> = all
  for r in stated where r.kind == max_vias {
    for t in reaches(r) where t.vias > most(r.hard) { too_many_vias(r, t, most(r.hard)) }
  }
  for r in stated where r.kind == path_length {
    for t in reaches(r) where t.whole and not keeps(t.length, r.hard) {
      finding(error, "si.length", at: r, place: t.place,
        message: tr("si.length.path", name: t.name, length: t.length))
    }
  }
}

/// `si.skew`: signals whose lengths or delays differ by more than they may from the one they are matched to: the one that
/// is named, else the longest.
check Matches(target: FabProfile) for layout {
  let lengths: Set<LengthMatch> = all
  for m in lengths {
    let of = reaches(m).filter((r) => r.whole)
    if of.len > 1 {
      let goal = longest(of)
      for r in of where abs(r.length - goal.length) > m.within { unequal(m, r, goal, m.within) }
    }
  }
  let delays: Set<DelayMatch> = all
  for m in delays {
    let of = reaches(m).filter((r) => r.whole)
    if of.len > 1 {
      let goal = latest(of)
      for r in of where abs(r.typical - goal.typical) > m.within {
        finding(error, "si.skew", at: m, place: r.place, labels: [(r.of, tr("si.here", name: r.name))],
          message: tr("si.skew.delay",
            name: r.name, delay: r.typical, other: goal.name, goal: goal.typical, within: m.within))
      }
    }
  }
  let stated: Set<Relation> = all
  for m in stated where m.kind == same_length or m.kind == skew {
    let of = reaches(m).filter((r) => r.whole)
    if of.len > 1 {
      let goal = longest(of)
      for r in of where abs(r.length - goal.length) > most(m.hard) { unequal(m, r, goal, most(m.hard)) }
    }
  }
}

fn longest(of: [Reach]) -> Reach {
  let end = of.map((r) => r.length).max()
  (of.filter((r) => r.leads) + of.filter((r) => r.length == end))[0]
}
fn latest(of: [Reach]) -> Reach {
  let end = of.map((r) => r.typical).max()
  (of.filter((r) => r.leads) + of.filter((r) => r.typical == end))[0]
}

fn unequal(at: Subject, r: Reach, goal: Reach, within: Length) -> Finding {
  finding(error, "si.skew", at: at, place: r.place, labels: [(r.of, tr("si.here", name: r.name))],
    message: tr("si.skew.message", name: r.name, length: r.length, other: goal.name, goal: goal.length, within: within),
    hint: tr("si.skew.hint"))
}

// ---- planes ------------------------------------------------------------------------------------------------------------------

fn open_plane(s: Spot) -> Finding {
  let split = tr("si.return_gap.split", name: s.items[0].on, length: s.size)
  let open = tr("si.return_gap.message", name: s.items[0].on, length: s.size)
  finding(warning, "si.return_gap", at: involved(s), place: s.place,
    message: if s.count > 1 then split else open,
    hint: tr("si.return_gap.hint"))
}

fn lone_via(s: Spot) -> Finding {
  finding(warning, "si.return_via", at: involved(s), place: s.place,
    message: tr("si.return_via.message", name: s.items[0].on, within: s.limit),
    hint: tr("si.return_via.hint"))
}

/// Capacitors take the return current from one plane to another.
fn bridges() -> Set<Instance> { parts_of(pins).filter((p) => p.fitted and made_from(p, Capacitor)) }

/// `si.return_gap` and `si.return_via`: a fast signal without a plane under it, or with a via that leaves its plane alone.
check ReturnPaths(target: FabProfile) for layout {
  let stated: Set<ReturnPath> = all
  for p in stated {
    for s in return_gaps(p.of, margin: p.margin) { open_plane(s) }
    for s in return_vias(p.of, within: p.within, bridges: bridges()) { lone_via(s) }
  }
  let is_stated = (n) => stated.values.any((p) => p.of.values.any((x) => net_of(x) == n))
  let fast = (nets where is HighSpeed).values.filter((n) => not is_stated(n))
  if fast.len > 0 {
    for s in return_gaps(fast, margin: 0.2mm) { open_plane(s) }
    for s in return_vias(fast, within: 2mm, bridges: bridges()) { lone_via(s) }
  }
}

/// Everything that is no supply.
fn signals() -> Set<Conn> { nets where not (self is Supply or self is Return or self is Earth) }

/// `si.parallel`: signals that run beside a fast one for too long.
check Crosstalk(target: FabProfile) for layout {
  let limits: Set<ParallelLimit> = all
  for l in limits {
    for s in parallel_runs(l.aggressor, victims: l.victim.or(signals()), longer: l.length, gap: l.gap, widths: l.widths,
      across: l.across) {
      finding(warning, "si.parallel", at: l, place: s.place, labels: s.items.map((i) => (i.of, named(i))),
        message: tr("si.parallel.message", a: s.items[0].on, b: s.items[1].on, length: s.size, max: s.limit),
        hint: tr("si.parallel.hint"))
    }
  }
}

// ---- supplies ----------------------------------------------------------------------------------------------------------------

/// `pdn.vias`, `pdn.cover` and `pdn.neck`: what a design asks of its planes.
check Planes(target: FabProfile) for layout {
  let vias: Set<SupplyVias> = all
  for v in vias {
    for s in few_vias(v.pins, count: v.count, drill: v.drill, within: v.within) {
      finding(warning, "pdn.vias", at: v, place: s.place, labels: [(s.items[0].of, named(s.items[0]))],
        message: tr("pdn.vias.message", a: named(s.items[0]), vias: s.count, count: v.count, within: v.within))
    }
  }
  let covers: Set<PlaneCover> = all
  for c in covers {
    let share = plane_share(c.part, c.of, c.layer).or(100%)
    if share < c.min {
      finding(warning, "pdn.cover", at: c, labels: [(c.part, tr("drc.item.part", part: c.part))],
        message: tr("pdn.cover.message", name: c.of, part: c.part, share: share, min: c.min))
    }
  }
  let necks: Set<PlaneNeck> = all
  for n in necks {
    for s in plane_necks(n.of, n.layer, below: n.min) {
      finding(warning, "pdn.neck", at: n, place: s.place,
        message: tr("pdn.neck.message", name: n.of, min: n.min))
    }
  }
}

// ---- direct current ----------------------------------------------------------------------------------------------------------

fn lost(d: Drop, stated: Subject, max: Voltage) -> Finding {
  finding(warning, "pdn.drop", at: stated, place: d.place, labels: [(d.pin, tr("pdn.drop.here", pin: d.pin))],
    message: tr("pdn.drop.message", name: d.net, drop: d.drop, pin: d.pin, current: d.current, max: max),
    hint: tr("pdn.drop.hint"))
}

/// What is left of the voltage of a net when `drop` is lost on the way, against what a pin requires.
fn is_too_low(r: RequirementOf, d: Drop) -> Bool {
  let n = net_of(r.point)
  let have = n.fields.filter((f) => is_potential(n, f)).map((f) => provided(n, f))
  have.any((c) => c.known and c.set.min >= r.set.min and c.set.min - d.drop < r.set.min)
}

/// `pdn.drop`: a rail loses more than its limit, or so much that a pin gets less than it requires.
check Drops(target: FabProfile) for layout {
  let limits: Set<DropLimit> = all
  for l in limits {
    let of = drops(l.of)
    for d in of where d.known and d.drop > l.max { lost(d, l, l.max) }
    if of.len == 0 {
      finding(warning, "pdn.drop", at: l, message: tr("pdn.drop.unknown"), hint: tr("pdn.unstated.hint"))
    }
  }
  for r in required("voltage") where r.level == operating {
    for d in drops(r.point) where d.known and is_too_low(r, d) {
      finding(warning, "pdn.drop", at: r.point, place: d.place, labels: [(r.stated, tr("erc.range.here"))],
        message: tr("pdn.drop.required", name: d.net, drop: d.drop, pin: d.pin, set: r.set),
        hint: tr("pdn.drop.hint"))
    }
  }
}

fn too_warm(w: WarmCopper) -> Finding {
  let message = match w.kind {
    via => tr("pdn.current.via", name: w.net, current: w.current, limit: w.limit, allowed: w.allowed),
    track => tr("pdn.current.track", name: w.net, width: w.width, current: w.current, rise: w.rise, allowed: w.allowed),
    neck => tr("pdn.current.area", name: w.net, width: w.width, current: w.current, rise: w.rise, allowed: w.allowed),
  }
  let hint = match w.kind {
    via => tr("pdn.current.more_vias", vias: w.vias, count: w.count),
    _ => tr("pdn.current.wider", width: w.needed, count: w.count),
  }
  finding(warning, "pdn.current", at: w.item.of, place: w.place, labels: [(w.net, tr("si.here", name: w.net))],
    message: message, hint: hint)
}

/// `pdn.current`: tracks, areas and vias that the stated current makes too warm.
check Heating(target: FabProfile) for layout { for w in warm_copper() { too_warm(w) } }

/// `pdn.unstated`: a supply of which nobody says how much it carries, so nothing above was checked for it.
check SilentSupplies(target: FabProfile) for layout {
  for s in silent_supplies() {
    finding(info, "pdn.unstated", at: s.net, message: tr("pdn.unstated.message", name: s.net, pin: s.pins[0], count: s.pins.len),
      hint: tr("pdn.unstated.hint"))
  }
}
