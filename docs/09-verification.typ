#import "lib.typ": *

= Verification: ERC, DRC and what comes before <verification>

The goal is that an error becomes visible as early as possible and with a reason. Checking is not a run at the
end but a property of the compiler: every change is immediately held against all rules. The electrical and the design
rules are `check` modules of std, written in Zap over queries of the design; Rust gives them only fast geometry. Each rule
on each scope is a query of the core, so checking stays incremental (@rulesinzap).

== Seven levels

#table(
  columns: (auto, 1fr, 1fr),
  [Level], [Checks], [Example finding],
  [1 Language], [Types, units, scopes, interface compatibility], [SPI with two chip selects connected to a device
    with one],
  [2 Electrical (ERC)], [Pin types, driver conflicts, floating inputs, missing pull-ups, provided vs. required for
    voltage, current, power, logic levels], [A 3.3 V output drives an input with `V_IH >= 3.5V`; a 6.3 V
    capacitor on a rail up to 5.5 V without margin],
  [3 Design intent], [Assertions, tolerance chains, current budget per rail, dissipation per part], [Sum of loads
    exceeds the regulator current],
  [4 Geometry (DRC)], [Clearances, widths, annular rings, drills, zone connections, unconnected nets, shorts],
    [Clearance 0.12 mm, required 0.2 mm],
  [5 Signal and power], [Impedance against the stackup, length, delay, reference plane, current density, creepage
    and clearance, domain separation], [A differential pair crosses a slot in the ground plane],
  [6 Manufacturing (DFM/DFA)], [Fab capabilities, solder mask slivers, assembly spacing, fiducials, test points,
    markings], [Mask sliver 0.05 mm, the fab can do 0.1 mm],
  [7 Output], [Generated manufacturing data is read back and compared with the design], [The drill file contains
    one hole fewer than the design],
)

An eighth kind of error does not exist in ZapDesigner: schematic and layout cannot drift apart, because both
arise from the same source.

== Electrical rule checks

Level 2 runs on every context, after the fields have settled (section 9.6 of the specification; `std::electrical::erc`).
Pins state both sides, under `when` guards where the part has settings:

```zap
require(vin, voltage: <= v_in_max, level: abs_max)
when mode == Fixed { provide(vout, voltage: v_out, current: <= i_out_max) }
when supply == V3_3 { unavailable(out_5v, because: "no 5 V output when powered from 3.3 V") }
```

Neither narrows; the checks compare. Per net and field the union of what pins provide (or the net's
bounded must set) must lie within every requirement (`erc.range`) and absolute maximum (`erc.abs_max`);
currents add up against what the sources deliver (`erc.overload`). Meanings on pins give drivers
(`erc.driver_conflict`, `erc.no_driver`), meanings on nets give obligations (`needs(self, PullUp)`, met by a part with
that purpose: `erc.obligation`), and the partitions follow from connectivity: parts without a return
(`erc.no_return`), ground islands (`erc.ground_island`) and signals
between supply domains of different voltage without a part in both (`erc.domain_crossing`). Every finding
names both sides with their source locations, is waivable with `waive` and levelled in `[lints]`.

Not yet: the coverage report below, and level 3 beyond `assert`.

== Design rules

The design rules are pure over the constructed board: placed pads, routed
tracks, poured zones and vias, against the limits of the target of the context (@target). They see the board as copper with
net and layers, holes, solder mask openings,
silkscreen strokes and courtyards, finds neighbours through a grid over their bounding boxes, and measures
with the exact integer geometry of the polygon kernel. The rules, each a `drc.*` code: clearance and
shorts between nets, track and area width, drills, annular rings, vias, hole to hole, copper to the edge,
parts and copper outside the outline (one finding for each), mask slivers, silkscreen width and silkscreen on pads,
courtyard overlap, unrouted nets (connectivity of the
copper against the netlist, zones included), dangling track ends and vias, and stated values below the
target. Findings are diagnostics by instance path: waivable, levelled in `[lints]`, shown by `zap check`
when the context has a target and by `zap drc` always; the board scene marks them on a layer of its own.

The rules of an assembler are checked in the same place, once for each provider that puts parts on the board: whether the service of the
stage takes the pitch, the smallest part, the sides, the board and its fiducials (errors), and what it advises against or what
makes joints fail (warnings): parts too close to each other or to the edge a panel is broken at, paste that stays in the
stencil, a small part between unlike copper, a pin in a plane without spokes, an open via in a land. The codes are `assembly.*`.
What the routing itself did not reach is checked in the same place: a tuned length (`route.tune`) and a connection without
a way (`route.unrouted`). The editor takes both from the board its background job lays out anyway; `zap check` from the
pinned and the stated copper. A check never routes. If nothing is pinned yet, it says so in one finding (`pin.missing`);
`zap solve route` routes and pins, `zap drc` checks what the router would make now.

Requirements on the copper of a net (`require(q, impedance: .., length: ..)`) and relations between tracks are checked with
them. Not yet: thermal relief rules beyond the minimum width.

Spacing by voltage (spec section 12.10) follows from the ranges of the nets: IPC-2221 for function, clearance and creepage of
IEC 60664-1 for stated insulation, around slots and over the edge. Of IPC-2221 the stricter of revisions B and C counts unless
the context names one. Both routers and the pours keep what the rules check. Grounds that nothing joins are a finding, and so
is a net without a voltage where something on the board can hurt somebody or the net leaves the board; `zap ready` lists the
other ones, and the tables that were used. The distances are measured on the board alone; they replace no certification.

== Deriving rules from fields

The heart of a good DRC is that rules are not maintained by hand but derived from what is known about the nets
(@spec).

#table(
  columns: (auto, 1fr, 1fr),
  [From], [Becomes], [Basis],
  [Current per segment, stackup, permitted temperature rise], [Minimum width, number of vias, width of zone
    connections], [the equation of IPC-2221 (IPC-2152 has charts only), checked over the solved field of the copper],
  [Voltage difference between two nets, isolation class, pollution degree], [Clearance and creepage, also across
    layers and around slots], [IPC-2221, IEC 62368-1 as table modules],
  [Impedance, stackup], [Width and spacing per layer, permitted layers], [Impedance calculator; field solver
    later],
  [Frequency, edge rate], [From which length on a net counts as a transmission line; stub lengths, termination],
    [Rules of thumb as modules, overridable],
  [Meanings and partitions], [Separation (analog from switching regulators), continuous reference plane, guard distance to
    aggressors], [Relations between meanings; border checks per partition (@facets)],
  [Dissipation, package], [Copper area, thermal vias], [Part data],
  [Fab profile], [Lower bounds for everything geometric], [A `FabProfile` per fab and process],
)

Every derived rule knows where it came from. A finding therefore reads as a chain: "track `board.psu.sw` segment 3
is 0.3 mm wide; required 0.8 mm; from `current <= 2.4A` (sum of `u2.vin` and `u3.vin`), outer layer 35 µm,
temperature rise 10 K; rule from the meaning `HighCurrent`

The standards tables themselves have not been cross-checked for this document.

== Rules and custom checks

Rules are modules of kind `check` that query the design and state findings (@rulesinzap):

```zap
check NoSmallResistors for electrical {
  for r in Resistor where value < 10Ω {
    finding(warning, "house.small", at: r, message: "{r}: too small")
  }
}

check CarriedRange for electrical {
  for n in nets, f in n.fields {
    let carried = provided(n, f)
    for req in requirements(n, f) {
      if not (carried.set in req.set) {
        finding(error, "house.range", at: req.point, hint: "change the source")
      }
    }
  }
}
```

A check of the project, of std and of an imported package runs in every context. Companies ship their checklists as a package; CI runs them on every push (`zap check --ci`, SARIF and JUnit
for the Git host's required checks). A review checklist becomes a check that
nobody forgets.

== Completeness: what is not specified

Most errors come not from violated rules but from missing ones. Hence a *coverage report*:

- Nets without a meaning, without a voltage, or without a derivable current.
- Pins without an electrical type, parts without limits.
- High-speed interfaces without an impedance profile in the stackup.
- Queries that match no object (probably a typo in the condition).

A project picks a strictness: in strict mode an unspecified net is an error, in lenient mode a hint.

== Waivers

```zap
waive("drc.clearance", at: [ant, gnd], within: antenna_feed, min: 0.1mm,
      because: "coplanar line per the vendor's reference design, section 4.3",
      by: "charlie", until: 2027-06-30)
```

A waiver lives in the source, is bound to location and rule, and has a reason, an author and optionally an
expiry. The expiry is compared against the build date, an input of the build (@architecture, "Determinism"),
never against the clock. A waiver shows up in diff and review, can be made approval-bound through the Git
host's code owners on the file that holds it, and reports when it no longer suppresses anything. Waivers of
class "safety" are human-only acts: a non-human transaction adding one is a proposal (@security).

== Behavior in the editor

- *Prevent rather than report.* The router does not allow violating routes in the first place (or only with a
  visible override). Width, clearance and permitted layers come from the net and its `route` while dragging.
- *Incremental.* After a change only affected objects are rechecked (spatial index plus dependencies).
- *Explanatory.* Every finding has a location, affected objects, the rule with its source, the derivation and,
  where possible, a suggestion as a ready operation ("widen to 0.8 mm").
- *The same for agents.* API and MCP deliver the same findings in structured form; an agent can ask what an
  operation would trigger before executing it.
- *Binding in CI.* CI blocks the merge on errors (the Git host's required checks); manufacturing data is only
  produced from an error-free state or with approved waivers.

== Severities

`error` (blocks output), `warning`, `info`; configurable per rule and per project. Plus the class "safety" for
rules from standards (isolation, creepage), which cannot be downgraded, only bypassed with a waiver.
