/// The electrical rules (spec section 9.6): what pins require against what their nets carry, who drives a net, and
/// what the purposes and meanings of the design promise.

use std::units::*
use std::electrical::*
use std::check::*
use std::conductor::system_net
use std::design::Purpose
use std::passive::{Resistor, Capacitor}
use std::i18n::{Text, tr}

/// The statements behind bounds, as labels.
fn provides(p: ProvisionOf) -> (Subject, Text) { (p.stated, tr("erc.provides", point: p.point, set: p.set)) }
fn delivers(p: ProvisionOf) -> (Subject, Text) { (p.stated, tr("erc.delivers", point: p.point, set: p.set)) }
fn draws(r: RequirementOf) -> (Subject, Text) { (r.stated, tr("erc.draws", point: r.point, set: r.set)) }

/// Why a net carries what it does: its sources, or the statements about it where it has none.
fn origin(n: Conn, f: FieldRef, carried: Carried) -> [(Subject, Text)] {
  if carried.by.len > 0 then carried.by.map((p) => provides(p))
  else stated_at(n, f).map((s) => (s, tr("erc.stated", name: n, field: f, set: carried.set)))
}
/// `erc.range` and `erc.abs_max` of every field whose value one source holds.
check Ranges for electrical {
  for n in nets, f in n.fields where not adds_up(n, f) {
    let carried = provided(n, f)
    for r in requirements(n, f) where not (carried.set in r.set) {
      if r.level == abs_max {
        finding(error, "erc.abs_max", at: r.point,
          message: tr("erc.abs_max.message", point: r.point, field: f, set: r.set, name: n, carried: carried.set),
          labels: [(r.stated, tr("erc.abs_max.here"))] + origin(n, f, carried),
          hint: tr("erc.abs_max.hint"))
      } else {
        finding(error, "erc.range", at: r.point,
          message: tr("erc.range.message", point: r.point, field: f, set: r.set, name: n, carried: carried.set),
          labels: [(r.stated, tr("erc.range.here"))] + origin(n, f, carried),
          hint: tr("erc.range.hint"))
      }
    }
  }
}

/// `erc.overload` and `erc.abs_max` of a field that adds up: what the pins draw together.
check Loads for electrical {
  for n in nets, f in n.fields where adds_up(n, f) {
    let total = drawn(n, f)
    let sources = provided(n, f)
    let loads = total.by.map((r) => draws(r))
    if sources.by.len > 0 and total.known and not (total.set in <= sources.set.max) {
      finding(error, "erc.overload", at: sources.by[0].point,
        message: tr("erc.overload.message", name: n, drawn: total.set, most: sources.set),
        labels: sources.by.map((p) => delivers(p)) + loads,
        hint: tr("erc.overload.hint"))
    }
    for r in requirements(n, f) where total.known and r.level == abs_max {
      if not (total.set in <= r.set.max) {
        finding(error, "erc.abs_max", at: r.point,
          message: tr("erc.abs_max.drawn", point: r.point, set: r.set, name: n, drawn: total.set),
          labels: [(r.stated, tr("erc.abs_max.here"))] + loads,
          hint: tr("erc.abs_max.spread"))
      }
    }
  }
}

/// `erc.multiple_sources`: two pins that hold one net at different voltages.
check Sources for electrical {
  for n in nets, f in n.fields where is_potential(n, f) {
    let by = provided(n, f).by
    let others = by.filter((p) => not same(p.set, by[0].set))
    if others.len > 0 {
      let (first, other) = (by[0], others[0])
      finding(warning, "erc.multiple_sources", at: other.point,
        message: tr("erc.multiple_sources.message",
          other: other.point, set: other.set, point: first.point, first: first.set, name: n),
        labels: [provides(other), provides(first)],
        hint: tr("erc.multiple_sources.hint"))
    }
  }
}

/// `erc.unavailable`: a pin that must stay open and is on a net with another pin or a port of the root.
check Closed for electrical {
  let closed: Set<Unavailable> = all
  for u in closed {
    let on: Set<Conn> = pins of u.at
    let others = (on - [u.at]).values
    if others.len > 0 {
      finding(error, "erc.unavailable", at: u.at,
        message: tr("erc.unavailable.message", point: u.at, reason: u.because, other: others[0]),
        labels: [(u, tr("erc.unavailable.here"))],
        hint: tr("erc.unavailable.hint"))
    } else {
      if is_outside(u.at) {
        finding(error, "erc.unavailable", at: u.at,
          message: tr("erc.unavailable.outside", point: u.at, reason: u.because),
          labels: [(u, tr("erc.unavailable.here"))],
          hint: tr("erc.unavailable.hint"))
      }
    }
  }
}

/// Those pins whose part is fitted: any other drives nothing and waits for nothing.
fn fitted_pins(pins: [Pin]) -> [Pin] { pins.filter((p) => parts_of(p).all((x) => x.fitted)) }

fn is_held(n: Conn) -> Bool {
  n is Supply or n is Return or is_outside(n) or n.fields.any((f) => provided(n, f).by.len > 0)
}

/// `erc.driver_conflict` and `erc.no_driver`.
check Drivers for electrical {
  for n in nets where leads(self) {
    let on = fitted_pins(pins_on(n))
    let outputs = on.filter((p) => p is Output)
    let drains = on.filter((p) => p is OpenDrain)
    let inputs = on.filter((p) => p is Input)
    if outputs.len > 1 {
      finding(error, "erc.driver_conflict", at: outputs[1],
        message: tr("erc.driver_conflict.message", first: outputs[0], other: outputs[1], name: n),
        labels: [(outputs[0], tr("erc.driver_conflict.output", point: outputs[0]))],
        hint: tr("erc.driver_conflict.hint"))
    } else {
      if outputs.len > 0 and drains.len > 0 {
        finding(error, "erc.driver_conflict", at: outputs[0],
          message: tr("erc.driver_conflict.drain", point: outputs[0], drain: drains[0], name: n),
          labels: [(drains[0], tr("erc.driver_conflict.open", point: drains[0]))],
          hint: tr("erc.driver_conflict.drain_hint"))
      }
    }
    if inputs.len > 0 and outputs.len == 0 and drains.len == 0 and not on.any((p) => p is Gpio) {
      if not system_net(n).values.any((x) => is_held(x)) {
        finding(warning, "erc.no_driver", at: inputs[0],
          message: tr("erc.no_driver.message", name: n, inputs: inputs),
          hint: tr("erc.no_driver.hint"))
      }
    }
  }
}

fn is_grounded(p: Conn) -> Bool { p is Return or (system_net(p) where is Return).len > 0 }

/// `erc.no_return`: a part with a supply pin and no pin on a return net.
check Returns for electrical {
  for part in parts_of(pins) where part.fitted {
    let supplies = (ports of part where is Supply).values
    if supplies.len > 0 and not (ports of part).values.any((p) => is_grounded(p)) {
      finding(warning, "erc.no_return", at: part,
        message: tr("erc.no_return.message", part: part, pin: supplies[0]),
        hint: tr("erc.no_return.hint"))
    }
  }
}

/// `erc.ground_island`: return nets of several parts that no part ties to the one with the most pins.
check Grounds for electrical {
  let grounds = nets where is Return and (parts_of(pins of self).len > 1 or is_outside(self))
  let islands = joined_by(grounds, parts_of(pins).filter((p) => p.fitted))
  for g in islands {
    let near = islands.filter((o) => same_board(o[0], g[0]))
    let most = near.map((o) => o.map((n) => (pins of n).len).sum()).max()
    let main = near.filter((o) => o.map((n) => (pins of n).len).sum() == most)[0]
    if g[0] != main[0] {
      finding(warning, "erc.ground_island", at: g[0],
        message: tr("erc.ground_island.message", name: g[0], main: main[0]),
        labels: [(main[0], tr("erc.ground_island.main", main: main[0]))],
        hint: tr("erc.ground_island.hint"))
    }
  }
}

/// The nets that supply a part.
fn rails(part: Instance) -> [Conn] { nets_with(part, Supply) }

fn share(a: Instance, b: Instance) -> Bool { rails(a).any((x) => rails(b).any((y) => same_system(x, y))) }

/// The fields in which two rails are known to differ, as in their voltage.
fn differing(x: Conn, y: Conn) -> [FieldRef] {
  x.fields.values.filter((f) =>
    is_potential(x, f) and provided(x, f).known and provided(y, f).known and provided(x, f).set != provided(y, f).set)
}

/// Whether two parts have supplies that differ.
fn apart(a: Instance, b: Instance) -> Bool { rails(a).any((x) => rails(b).any((y) => differing(x, y).len > 0)) }

/// Whether a system net is a signal. Supplies, returns and protective earth join domains on purpose.
fn is_signal(n: Conn) -> Bool { (system_net(n) where is Supply or is Return or is Earth).len == 0 }

/// Whether two parts on a signal are in different domains and none of the parts there is in both.
fn crosses(a: Instance, b: Instance, on: [Instance]) -> Bool {
  not share(a, b) and apart(a, b) and not on.any((c) => share(c, a) and share(c, b))
}

/// `erc.domain_crossing`: a signal between parts of different supplies, without a part that has both.
check Domains for electrical {
  for n in nets where leads(self) and is_signal(self) {
    let on = first_on_each(parts_of(pins_on(n)).filter((x) => x.fitted), Supply).filter((x) => rails(x).len > 0)
    let crossings = pairs_of(on, on).filter((p) => crosses(p[0], p[1], on))
    if crossings.len > 0 {
      let (a, b) = crossings[0]
      let (x, y) = pairs_of(rails(a), rails(b)).filter((p) => differing(p[0], p[1]).len > 0)[0]
      let f = differing(x, y)[0]
      let (at_x, at_y) = (provided(x, f), provided(y, f))
      finding(warning, "erc.domain_crossing", at: n,
        message: tr("erc.domain_crossing.message",
          name: n, a: a, rail_a: x, set_a: at_x.set, b: b, rail_b: y, set_b: at_y.set),
        labels: [(a, tr("erc.domain_crossing.here", part: a)), (b, tr("erc.domain_crossing.here", part: b))]
          + origin(x, f, at_x) + origin(y, f, at_y),
        hint: tr("erc.domain_crossing.hint"))
    }
  }
}

// ---- purposes and obligations (spec section 9.4) ------------------------------------------------------------------------

fn touches(part: Instance, n: Conn) -> Bool { (pins of part where same_system(self, n)).len > 0 }

/// The pins of a part that are on none of the nets a purpose names.
fn free_pins(p: Purpose) -> [Pin] {
  (pins of p.part).values.filter((q) => not arguments(p.meaning).any((a) => same_system(a, q)))
}

/// Whether a purpose that needs a rail has a free pin on it.
fn has_rail(p: Purpose) -> Bool {
  let free = free_pins(p)
  let up = not means(p.meaning, PullUp) or free.any((q) => net_of(q) is Supply)
  let down = not needs_return(p) or free.any((q) => net_of(q) is Return)
  up and down
}

fn needs_return(p: Purpose) -> Bool {
  means(p.meaning, PullDown) or means(p.meaning, Decoupling) or means(p.meaning, Bulk)
}

/// Whether a part is connected as its purpose says.
fn holds(p: Purpose) -> Bool { arguments(p.meaning).all((a) => touches(p.part, a)) and has_rail(p) }

/// `erc.purpose`: a part that is not connected as its purpose says.
check Purposes for electrical {
  let stated: Set<Purpose> = all
  for p in stated {
    for a in arguments(p.meaning) where not touches(p.part, a) {
      finding(error, "erc.purpose", at: p,
        message: tr("erc.purpose.message", part: p.part, purpose: p.meaning, name: a),
        hint: tr("erc.purpose.hint"))
    }
    if not has_rail(p) {
      finding(error, "erc.purpose", at: p,
        message: tr("erc.purpose.rail", part: p.part, purpose: p.meaning),
        hint: tr("erc.purpose.hint"))
    }
  }
}

fn resistors_on(n: Conn) -> [Instance] { parts_of(pins_on(n)).filter((x) => x.fitted and made_from(x, Resistor)) }
fn capacitors_on(n: Conn) -> [Instance] { parts_of(pins_on(n)).filter((x) => x.fitted and made_from(x, Capacitor)) }

/// The parts that look as if they served a purpose for a net, though none says so.
fn lookalikes(n: Conn, by: Meaning) -> [Instance] {
  let resistors = resistors_on(n)
  let capacitors = capacitors_on(n)
  let up = resistors.filter((r) => means(by, PullUp) and (pins of r where net_of(self) is Supply).len > 0)
  let down = resistors.filter((r) => means(by, PullDown) and (pins of r where net_of(self) is Return).len > 0)
  let across = capacitors.filter((c) => means(by, Decoupling) and (pins of c where net_of(self) is Return).len > 0)
  up + down + across
}

/// `erc.obligation` and `erc.obligation_implicit`: what a meaning needs and no part states.
check Obligations for electrical {
  for o in demands() {
    let n = o.net
    let sources = o.stated.map((s) => (s, tr("erc.obligation.here", by: o.by)))

    let met = purposes_on(n).any((p) => p.part.fitted and means(p.meaning, o.by) and holds(p))
    if pins_on(n).len > 1 and not (met or system_net(n).values.any((x) => is_outside(x) or has_meaning(x, o.by))) {
      let parts = lookalikes(n, o.by)
      if parts.len > 0 {
        finding(warning, "erc.obligation_implicit", at: parts[0],
          message: tr("erc.obligation_implicit.message", part: parts[0], name: n, by: o.by),
          labels: sources,
          hint: tr("erc.obligation_implicit.hint", part: parts[0], name: n, by: o.by),
          fix: purpose_call(parts[0], o.by, n))
      } else {
        finding(warning, "erc.obligation", at: n,
          message: tr("erc.obligation.message", name: n, by: o.by),
          labels: sources,
          hint: tr("erc.obligation.hint", by: o.by))
      }
    }
  }
}
