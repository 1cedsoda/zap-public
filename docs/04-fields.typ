#import "lib.typ": *

= Fields, meanings and the resolver <spec>

A net is more than a connection, a pin more than a name, a part more than a number. What matters for layout,
checking and sourcing is what is known about them: which voltage, which current, which frequency, what kind
of signal, how accurate, how much room is left. The quantities are carried by *fields*, the kinds by *meanings*. This
chapter defines both, how statements about them combine, how they are attached to nets, pins and groups, and how the
resolver works out what holds. The exact rules are sections 8 and 9 of the specification.

== Fields <fields>

#decision[One concept: fields][A net, an interface, a port and an instance each have typed *fields*. The voltage on a
net, the speed of an `I2C` bus and the resistance of a part are the same kind of thing: a value with the layers must,
prefer and origin (@intent), narrowed by every statement about it (@refine). The fields of a net are declared by its
connection kind, those of an interface with `field`; a quantity parameter of a module is a field too, and so is an `out`,
a result that users of the module read. Packing nets into an interface packs their fields with them, and unpacking gives
them back.]

A port is typed by what it connects: a single net, an interface (a group of nets) or a collection of either. Because the
fields travel with the net, a module can read what arrives at one port and state what leaves at another:

```zap
interface Logic {
  net sig is Digital
  field v_io: Voltage
  field speed: Frequency
}

module LevelShifter() {
  port a: Logic
  port b: Logic
  port vcca: Power
  port vccb: Power

  a.v_io = vcca.voltage                 // fields are related, not assigned: narrowing in both directions
  b.v_io = vccb.voltage
  b.speed = min(a.speed, 100MHz)
}
```

Whatever is connected to `a` learns its I/O voltage from the rail on `vcca`; the far side of `b` learns its
speed limit from the near side of `a`. Nobody annotates the nets in between. This is the inference of @refine
made explicit: relations between fields, written in modules, evaluated across the whole design.


== Three building blocks

#table(
  columns: (auto, 1fr, 1fr),
  [Block], [What it is], [Example],
  [Field], [A typed quantity of a net, an interface or an instance.],
    [`voltage: 4.5V .. 5.5V`],
  [Meaning], [A declared name that says what something *is*, and may imply other meanings, bounds, requirements and
    relations.], [`Supply`, `RF`, `Usb2Data`],
  [Group], [A set of nets that share something. Two forms: an *interface* (members have names) and a *query* or list
    (plain membership).], [`DiffPair`, `nets where is Supply`],
)

== Fields on a net

```zap
net vbus is Supply { voltage: 4.5V .. 5.5V, current: <= 3A }
net ant is RF { frequency: 2.4GHz .. 2.5GHz, impedance: 50Ω ± 10% }
net vref is Analog + Sensitive { voltage: 2.5V ± 0.1% }
```

The connection kind `Net` of `std::electrical` declares them; it is library, not language:

#table(
  columns: (auto, 1fr),
  [Field], [Meaning],
  [`voltage`], [Voltage against the net's reference ground; one value for all points of the net.],
  [`current`, `current_peak`], [Continuous and peak current; the stated amounts of the points add up.],
  [`protection`], [What the fuse, breaker or limited supply before the net lets through for long.],
  [`frequency`, `rise_time`], [Fundamental frequency and edge time; they decide from when on trace length matters.],
  [`impedance`], [Characteristic impedance of the copper.],
  [`width`, `length`, `vias`, `skew`], [Quantities of the routed copper, known after routing. They may be required and
    asserted, not stated.],
)

Another medium declares its own kind with its own fields, which are then available in checks, queries and the views:

```zap
dim VolumeFlow = Length ^ 3 / Time
connection Pipe: fluid {
  across pressure: Pressure
  through flow: VolumeFlow
  field temperature: Temperature
}
```


== Slicing: facets instead of one domain <facets>

"Analog", "digital", "RF", "high speed", "power" are not one list to pick from. An antenna feed is analog and
RF; a clock is digital and high-speed; a gate-drive node is digital, high-voltage and an aggressor. A single
`domain` field forces a wrong choice. What is known about a net is therefore sliced into groups that are independent of
each other, and only those that really partition the design are exclusive.

#table(
  columns: (auto, auto, 1fr),
  [Slice], [Shape], [Values and source],
  [Role], [one meaning], [`Signal`, `Supply`, `Return`, `Shield`, `Earth`, an `exclusive` family. Declared on the port or
    interface, so it is rarely written by hand.],
  [Kinds], [any meanings], [Nature: `Analog`, `Digital`, `RF`. Function: `Clock`, `Reset`, `Feedback`, `Sense`.
    Interference: `Sensitive`, `Aggressor`. Any combination is valid.],
  [Derived], [any meanings], [`HighSpeed`, `HighVoltage`, `HighCurrent`: they follow from quantities.],
  [Quantities], [ranges], [`voltage`, `current`, `frequency`, `rise_time`, `impedance`. The facts most derived meanings
    follow from.],
  [Partitions], [which one], [The ground a net refers to, the supply it lives on. They follow from connectivity and are
    the real, mutually exclusive "domains" of a design.],
)

*Meanings are derived where possible.* A derived meaning is a named query, and a project can declare its own:

```zap
meaning HighSpeed = nets where rise_time <= 1ns
meaning HighVoltage = nets where voltage >= 60V
meaning HighCurrent = nets where current >= 2A
meaning Motor                                // without a rule, stated by hand
```

Declaring `rise_time: 300ps` thus makes a net `HighSpeed` without anyone saying so. Meanings that cannot be derived
(`Analog`, `Sensitive`, `Clock`) come from ports and interfaces: an ADC input port is `Analog + Sensitive`, so the net
connected to it is too. A net has the meanings of everything connected to it.

*What meanings imply applies at once.* A net that is `Analog` and `RF` gets what both imply. Bounds combine by
intersection, so the strictest wins; if the intersection is empty, that is a finding that names both sources, not a
silent choice.

*Partitions are checked at their borders.* A signal that joins parts whose supplies carry disjoint voltages needs a part
that has both supplies: a level shifter, an isolator (`erc.domain_crossing`). Ground nets with parts on each that nothing
joins are reported (`erc.ground_island`). This is the same idea as power-domain checks in chip design, applied to boards
and cabinets.

#note[The word "domain"]["Domain" is kept for two things only: the partitions above and the domain packages of @domains
(PCB, cabinet). Kinds of signals are meanings.]

== Provided and required <provreq>

Every electrical field has two sides besides what the design states, and checking compares them:

- *Provided* (what is present): comes from sources. A regulator output delivers `3.3V ± 2%`, a connector
  `4.5V .. 5.5V`.
- *Required* (what is allowed): comes from consumers and limits. A pin tolerates `<= 3.6V`, a capacitor `<= 16V`.

```zap
provide(vout, voltage: 3.3V ± 2%, current: <= 500mA)
require(vin, voltage: 2.7V .. 5.5V, because: "ds 6.3")
require(vin, voltage: -0.3V .. 6V, level: abs_max)
require(vdd, current: 12mA)                                // what it draws; the draws add up
```

On one net, the provided sets of all sources are united and the required sets of all consumers intersected. If provided
is not within required, that is an error with both source locations. Currents add up along the net, and the sum has to
stay within what the sources deliver (@verification).

So three sets are kept apart for every electrical field: *must* (relations, the bodies of nets and ports, `out`s; narrowed
by propagation), *provided* and *required*. `provide` and `require` never narrow, relations always do, and the check is
`provided ⊆ required ∩ must`. Without any provider, the net's must set counts as provided when it is bounded on both sides
(@fieldsem).

Many fields need not be entered by anyone: they follow from the connected parts. A net on a regulator output
has its voltage; a net on a crystal is a clock. What is entered by hand is what the parts cannot know (cables to
the outside, mains voltage, the current of a load on a connector).


== Fields are a type system that narrows <refine>

Bounds behave like types, with one difference from the type systems of programming languages: nothing is ever
extended, everything is narrowed. A bound describes a set of allowed values. Every further statement about the
same field, from whatever source, is intersected with what is already there, so the set can only shrink.
If it becomes empty, two statements contradict each other and that is an error.

#table(
  columns: (1fr, 1.4fr),
  [In a programming language], [Here],
  [Type (shape of a value)], [Connection kind and interface: which nets exist, with which fields.],
  [Refinement or subtype], [A meaning that implies another: `meaning Audio: Analog { .. }` allows a subset of what
    `Analog` allows.],
  [Type check at a call], [Connecting: what the sources *provide* must lie within what the consumers *require*.],
  [Type parameters, dependent types], [Bounds that depend on parameters, settings and on what other pins
    carry.],
  [Type inference], [Fields propagate from sources along nets and through modules, so most nets are
    never annotated by hand.],
  [Type error], [A finding that names every statement involved and where it comes from.],
  [Cast, `unsafe`], [`waive` with a reason: it silences the finding, it does not widen the set.],
)

*Layers.* Statements come from many places. Each may only narrow what the others say, and the checker keeps
the origin of every bound:

#table(
  columns: (auto, 1fr, 1fr),
  [Layer], [Says], [Example],
  [Kind], [What can be stated at all.], [A `Net` has voltage and current; a pipe has pressure.],
  [Part: absolute limits], [Beyond this the part is damaged.], [`vin` absolute maximum 6 V.],
  [Part: operating conditions], [Within this the part works as specified.], [`vin` 2.7 V to 5.5 V.],
  [Part: configuration], [What holds in the selected setting.], [Powered from 3.3 V: `out_5v` is not
    available.],
  [Interface or standard], [What a protocol demands.], [I2C fast mode: rise time at most 300 ns.],
  [Company and project], [House rules and derating.], [Capacitors at no more than 50% of rated voltage.],
  [Design intent], [What this design states at this place.], [`net vbus { current: <= 3A }`.],
  [Context], [What one edition, prototype or series changes, as patches.], [Series: `r_sda` is `2.2kΩ ± 1%`.],
  [Resolution], [What the chosen part really is.], [Generic `10kΩ ± 5%` becomes a concrete 1% part.],
  [Layout and test], [What was built and measured.], [Trace carries 2.1 A; simulated ripple 18 mV.],
)


== Requirements carry intent <intent>

`10kΩ ± 1%` does not say whether 1% was computed from an accuracy budget or typed out of habit, nor whether
0.1% would be welcome, harmless or harmful. A selection engine cannot do well without knowing. A field
therefore has three layers instead of one range:

#table(
  columns: (auto, 1fr, 1fr),
  [Layer], [Meaning], [Written],
  [Must], [The hard set. Outside it the design is wrong. Only this layer takes part in narrowing and
    checking (@refine).], [`tolerance: <= 5%`],
  [Prefer], [Where inside the hard set the designer would like to be: a target point, a direction (`lower`,
    `higher`), or "indifferent"; in general a score function over the hard set (below). A preference never causes an error;
    it is an input to selection and to the solvers.], [`prefer <= 1%`, `prefer lower`, `prefer 10kΩ`, `prefer any`],
  [Origin], [Why the bound is there. Recorded automatically, and optionally stated.], [`because "ADC error
    budget"`],
)

```zap
let r_fb = Resistor(value: 10kΩ, tolerance: <= 1% because "sets v_out within 2%") { a: vout, b: fb }
let r_pu = Resistor(value: 2.2kΩ .. 10kΩ prefer 4.7kΩ, tolerance: <= 5% prefer any) { a: v3, b: sda }
let c_out = Capacitor(value: >= 10uF, esr: 5mΩ .. 100mΩ because "stability", v_rated: >= 10V prefer higher) { a: vout, b: gnd }
```

*Preference is a function.* A plain range only says inside or outside. The *prefer* layer turns the inside
into a landscape: a score from 0 (barely acceptable) to 1 (ideal) for every value within *must*. The hard set
stays a set, so narrowing and checking are unchanged; the score is read only by selection, the solvers and advice.

#table(
  columns: (auto, 1fr),
  [Written], [Meaning],
  [`tolerance: <= 5% prefer lower`], [Linearly better towards zero.],
  [`leakage: <= 1uA prefer lower(asymptotic(10nA))`], [Better when lower, but below about 10 nA there is
    almost nothing more to gain.],
  [`v_rated: >= 10V prefer higher(exp(10V))`], [Each step up is worth less than the one before.],
  [`value: 2.2kΩ .. 10kΩ prefer 4.7kΩ`], [Peak at 4.7 kΩ, falling off linearly to both bounds.],
  [`f_sw: 400kHz .. 2.2MHz prefer away_from(455kHz)`], [Anything but close to that frequency.],
  [`esr: 5mΩ .. 100mΩ prefer 20mΩ .. 50mΩ`], [Ideal in the middle, tolerable at the edges.],
  [`prefer steps([(0.2mm, 0.2), (0.3mm, 1)])`], [Thresholds, as price classes have them.],
  [`prefer (x) => ..`], [Any pure function from the value to a score.],
  [`prefer lower(weight: 3)`], [How much this preference counts against others; 1 without it.],
)

- A score is dimensionless, so preferences on different fields can be added. How scores trade against money is said where
  parts are chosen: `rate` in the `Selection` of a context is the price of one full point of score.
- For the same field, the innermost `prefer` wins; preferences on different fields add with their weights.
  Curves are evaluated on the part's own range, taking the worst point, so a 5% part is scored at 5%, not at
  its nominal.
- The same curves serve the layout: `apart(a, b, min: 0.2mm, prefer: higher(asymptotic(0.5mm)))` lets the solver spread
  things where there is room (@purpose).
- The explanation of a choice shows the scores: which preference a candidate lost on, and by how much.

The origin of every bound is one of:

#table(
  columns: (auto, 1fr, 1fr),
  [Origin], [Where it comes from], [How selection and advice treat it],
  [Derived], [Computed by the resolver from other fields: a tolerance budget split over a divider, a voltage
    rating from the rail.], [Firm. To loosen it, change what it was derived from.],
  [Stated], [Written by the designer, ideally with `because`.], [Firm. Advice may point at it but not
    question the reason.],
  [Default], [From a `default` statement or a library default ("resistors 1% unless said otherwise"); a start value,
    never a narrowing (@patches).], [Soft: a candidate for relaxing; advice says what relaxing would save.],
  [Standard or policy], [From an interface, a safety standard, the company catalog.], [Firm, and names the
    document.],
  [Target], [From the factory or line the context is built for.], [Firm for that context only.],
)

Consequences:

- *The best way to state a tolerance is not to state it.* The designer writes the goal where it lives
  (`v_out: 3.3V ± 2%`); the resolver derives what the divider resistors may be and splits the budget. The
  derived bound is then exactly as tight as needed, and it changes when the goal changes.
- *"Better" is not always acceptable.* A capacitor with lower ESR can make a regulator unstable; a faster
  op-amp can oscillate. So over-specification is neither allowed nor forbidden in general: anything inside
  *must* is acceptable, anything outside is not, and fields where both directions matter are written
  two-sided.
- *Preferences make the acceptable set a landscape, not a flat interval.* Selection moves inside it
  according to the objective; without a stated preference a field is indifferent and costs decide.


== Requirements on pins, and what depends on configuration <pinspec>

A pin carries the same two sides as a net (@provreq): what it *requires* from the net and what it *provides* to it. Both
may depend on the part's parameters and on other pins. A `when` guard selects statements; it is a condition on
declarations, not general branching, and the UI shows which guards are active.

```zap
enum Rail { V5, V3_3 }

component PowerPath(supply: Rail) {                // a setting of the part
  port pwr_in: Net is Supply
  port out_5v: Net is Supply
  port io: [Net; 8] is Gpio

  require(pwr_in, voltage: -0.3V .. 6V, level: abs_max)
  when supply == V5 {
    require(pwr_in, voltage: 4.5V .. 5.5V)
    provide(out_5v, voltage: 5V ± 5%, current: <= 100mA)
  }
  when supply == V3_3 {
    require(pwr_in, voltage: 3.0V .. 3.6V)
    unavailable(out_5v, because: "no 5 V output when powered from 3.3 V")
  }
  require(io, voltage: -0.3V .. pwr_in.voltage.max + 0.3V)    // depends on what pwr_in actually carries
}
```

Connecting anything to `out_5v` in the 3.3 V setting is an error with the stated reason. Supplying `pwr_in`
from a 5 V rail in the 3.3 V setting is an error that names the rail and the guard. The `io` pins tighten
automatically with the supply, so a 5 V signal on `io` passes in one setting and fails in the other.

Where a configuration comes from:

#table(
  columns: (auto, 1fr, 1fr),
  [Source], [How it is written], [Checked how],
  [Setting], [A parameter at the instance: `PowerPath(supply: V3_3)`.], [The selected guards apply.],
  [Inferred from the circuit], [A guard on what is connected: `when pwr_in.voltage in 3.0V .. 3.6V { .. }`.], [It is judged
    on the settled values. A guard that is neither true nor false is a finding and applies nothing. It may state
    requirements, not create parts or connections.],
  [Left open], [An argument with several values (`X7R | C0G`).], [Selection picks one that satisfies everything and records
    it in the lock.],
  [Run-time state], [Not in the language: a test sweeps the states of a design (@testing).], [Checks hold for the stated
    ranges.],
)

*Computed values.* A provided value may be any expression or function. An adjustable regulator provides a voltage computed
from the resistors around it, tolerances included, and that range is what every pin downstream is checked against:

```zap
provide(vout, voltage: v_ref * (1 + r_top.value / r_bot.value))     // ranges in, range out
```

Vendor tables and involved behavior (derating curves) are functions in code mode or compiled code; the result is still a
fact and is checked the same way.

*Propagation through modules.* A module states how fields pass through it: a series element relates the voltages on both
sides, a regulator maps its input range to its output range, a level shifter maps one logic family to another. Inference
therefore does not stop at the first part: the checker knows what arrives at a pin three boards away (@domains).

*Obligations of a pin* belong to the same mechanism: it must be connected or marked `nc` (every port), it must not be
connected (`unavailable`), it needs a pull-up when it is open drain, it needs a decoupling capacitor nearby (@purpose).
Each can stand under a guard.

#decision[One mechanism for types, requirements and rules][Shape is checked by kinds and interfaces; everything else
is narrowing by intersection across the layers above; `waive` silences a finding with a reason, and values are replaced
only by patches (@patches). Generic parts, bounds on nets, requirements of pins, configuration and contexts are the same
operation on the same kind of value. This is the constraint lattice of the core (@host), and it is what makes a strong ERC
possible without a separate rule language per topic.]


== Groups: interfaces, lists and queries

*Interface* (already in @language): members have names, and relations can refer to them.

```zap
interface DiffPair {
  net p
  net n
  field z_diff: Impedance
}
interface SPI(n_cs: Int = 1, mode: SpiMode = Mode0) {
  net sclk is SPI.sclk
  net mosi is SPI.mosi
  net miso is SPI.miso
  net cs: [Net; n_cs] is SPI.cs
  field speed: Frequency
}
```

SPI variants are parameters of the same interface.

*Lists and queries*: membership without names, for nets that merely share requirements. They are ordinary values, and a
statement that expects one net applies to each of them. A net can be in several.

```zap
let power_nets = [vbus, v_bat, motor.phase[0]]
let fast = nets where frequency >= 50MHz
require(power_nets, width: >= 0.5mm)
require(fast, vias: <= 2)
```

What is meant for every design that has such nets belongs into a meaning, which carries it along: whoever connects a
`Usb2Data` pair gets its impedance and its largest length without knowing them.

```zap
meaning Usb2Data: Digital {
  require(self, impedance: 90Ω ± 10%)
  require(self, length: <= 150mm)
}
```


== Precedence

When several statements apply to one net:

+ Bounds are intersected, not overwritten. Two incompatible statements are an error.
+ Requirements all apply at once; the stricter one wins (`width: >= 0.3mm` and `width: >= 0.5mm` yields 0.5 mm).
+ A statement at the narrower location may *tighten* what comes from outside. Nothing relaxes it: a `waive`
  with a reason silences the resulting finding (@verification), and a different value is a patch (@patches).


== Requirements on the layout, and rules

The same mechanism reaches the copper. The routed width, length, vias and skew are fields of the net, so they are required
like a voltage; everything about positions is a relation of `std::relations` (@layout), and both may be limited to a region:

```zap
require(usb.d.p, length: <= 150mm, vias: <= 2)
skew(usb.d.p, usb.d.n, max: 0.15mm)
apart(Aggressor, Sensitive, min: 2mm)          // every pair of nets with these meanings
inside(rf_parts, rf_area, margin: 1mm)
```

A rule that goes beyond that is a `check` module: code over the finished design that states findings. The electrical and the
design rules of std are written the same way (@verification, @rulesinzap).

```zap
check NoSmallResistors for electrical {
  for r in Resistor where value < 10Ω {
    finding(warning, "house.small", at: r, message: "{r}: too small")
  }
}
```

A module brings its requirements along: whoever wires a `Usb2` interface gets the impedance without knowing it. What the
fab can make is a value of the context, not a rule of the design (@production).


== The resolver <resolver>

One engine answers every question of the form "what may this field be": type checking of connections, checking of
requirements, generic part selection, configuration, pin assignment. It works in two phases:

+ *Propagation.* Every relation narrows the ranges of the fields it mentions, repeatedly, until nothing
  changes. Narrowing only ever shrinks a range; it ends because propagation runs per cycle of relations with a
  hard step bound and hands a cycle that has not converged to the cycle solver (@termination). Nothing is
  rounded to a grid to make it stop. An empty range is an error with the chain of statements that led to it.
+ *Choice.* Fields that are still open and discrete (which part, which pin) are decided by
  search, with a cost function (price, count of distinct parts, preferences). Results are pinned in the lock.

Every bound remembers where it came from, so an error reads as a derivation: "`u3.io[2]` allows at most 3.9 V
because `u3.pwr_in` is 3.0 V to 3.6 V because `supply` is `V3_3`; the net carries 5 V ± 5% from `j1.vbus`".

#risk[The resolver is the hardest component][Propagation is sound but not complete: over nonlinear relations
it can leave ranges wider than necessary, which means missed findings or false alarms. Choice is a
combinatorial search and can blow up. Countermeasures: relations restricted to a known set of operations with
defined inverse narrowing; finite domains for everything that is searched; a step budget with a clear "could
not decide" finding instead of a hang; and the lock, so a solved design is checked, not solved again.]


== Pin assignment as a constraint <pinassign>

Devices with selectable functions (MCU, FPGA, connectors) say what each pin *can* become; consumers ask for an interface.

```zap
component Mcu() {
  port vdd: Net is SupplyIn
  port vss: Net is Return
  port pb6: Net can [I2C(1).scl, UART(1).tx, Gpio]
  port pb7: Net can [I2C(1).sda, UART(1).rx, Gpio]
  port pa9: Net can [I2C(2).scl, Gpio]
  port pa10: Net can [I2C(2).sda, Gpio]
}

module Main() {
  let mcu = Mcu() { vdd: v3, vss: gnd, _: nc }
  let bus = assign(mcu, I2C)                 // the solver picks pins of one peripheral
  pin(bus.sda, mcu.pb7)                      // a person may fix one
  connect sensor.i2c, bus
}
```

The choice is pinned in `zap.lock/` and counts as a connection.


== Meanings: one system for roles, kinds, interface members and capabilities <meanings>

Four things say what a net or pin *is*: its role (`Supply`, `Return`), its kind (`Analog`, `RF`, `Clock`), the part it
plays in an interface (`sda`, `scl`), and the alternatives a pin offers for pin assignment. They are four spellings of one
idea: a net or pin has *meanings*, and a pin can additionally *offer* meanings it might take. Zap has one system for them
(@meaningsem).

*A meaning is a declared name with implications.* Libraries declare meanings in a hierarchy; a more specific meaning
implies the more general ones and may imply bounds, requirements and relations.

```zap
meaning Signal
meaning Supply
meaning Return
exclusive [Signal, Supply, Return]                       // one of them per net

meaning Digital: Signal
meaning Clock: Digital
meaning OpenDrain: Digital { needs(self, PullUp) }       // an obligation
meaning Analog: Signal
meaning RF: Analog
meaning Sensitive                                        // free to combine

meaning I2C {                                            // members, used as I2C.scl
  scl: Clock + OpenDrain { self.rise_time in <= 1000ns }
  sda: OpenDrain { self.rise_time in <= 1000ns }
}
meaning UART { tx: Digital, rx: Digital, pairs tx <-> rx }   // what connects to what
```

Three relations use the same vocabulary:

#table(
  columns: (auto, 1fr, 1fr),
  [Relation], [Says], [Written],
  [*is*], [The net or pin has this meaning (and everything it implies).], [`net clk is I2C.scl`, or implied by
    an interface member],
  [*can*], [The pin may take one of these meanings; which one is decided by assignment.], [`port pb7: Net
    can [I2C(1).sda, UART(1).rx, Gpio]`],
  [*derived*], [The meaning follows from fields by a query.], [`meaning HighSpeed = nets where rise_time <=
    1ns`],
)

What follows from it:

- *Checking.* Connecting nets whose meanings exclude each other is a finding (`Supply` with `Signal`; `UART.tx`
  with `UART.tx` where `pairs` asks for `rx`). Bounds and requirements attach to meanings, so every net that `is
  I2C.scl` gets the pull-up and rise-time requirements, whether it came from an interface or was stated by
  hand.
- *Pin assignment is choosing among `can`.* Peripherals are numbered (`I2C(1)`, `I2C(2)`), so the solver knows that `sda`
  and `scl` must come from the same one.
- *Search and agents.* "All I2C clocks", "every pin that could be an ADC input", "nets that are RF and near a
  switching node" are queries over one vocabulary.
- *Import.* Foreign pin tables (vendor CSV, KiCad pin types, IBIS models) map to meanings instead of free
  text.

*Interfaces stay, as bundles.* Meanings say what one net is; they cannot say which nets belong together.
An interface is still needed for grouping (this `sda` belongs to that `scl`), for identity (bus 1 versus
bus 2), for fields shared by the group (bus speed, voltage), for multiplicity (`cs: [Net; n]`) and for
pairs. An interface does not invent roles of its own: its members *are* meanings (`net scl is I2C.scl`). A bare net can
carry `is I2C.scl` without any interface, which is how hand-drawn or imported schematics get the same checks.

*What stays separate.* Partitions (which ground, which supply) say *which*, not *what*, and follow from connectivity.
Quantities (voltage, current, impedance) stay fields. A meaning may imply bounds on them, never replace them.


== Purpose and affinity: parts say why they are there <purpose>

A schematic shows that a resistor connects `sda` to `3V3`; it does not say that this resistor *is* the
pull-up of `sda`, or that a capacitor *is* the decoupling of `u1.vdd` and belongs next to that pin. The
reader infers it. Zap can say it, and saying it pays off three times: the check becomes exact, the layout knows where the
part belongs, and a person or agent reading the design sees the purpose of every part.

*Purpose is a meaning on an instance, with arguments.* The same vocabulary as nets, attached to a part:

```zap
meaning PullUp(of: Net) { near(self, of, prefer: lower) }
meaning Decoupling(of: Pin) {
  near(self, of, max: 3mm, prefer: lower)
  loop(self, of, prefer: lower)
}

module Sensor() {
  let r_sda = Resistor(value: 4.7kΩ ± 5%) { a: v3, b: sda }
  purpose(r_sda, PullUp(sda))
  let c_vdd = Capacitor(value: 100nF ± 10%) { a: u1.vdd, b: gnd }
  purpose(c_vdd, Decoupling(u1.vdd))
}
```

- A part may have several purposes; the arguments are checked against its connections (a `PullUp(sda)` that does not
  touch `sda` and a supply is `erc.purpose`).
- *Obligations are met only by declared purposes.* `needs(self, PullUp)` on `I2C.sda` is satisfied by a part whose purpose
  is `PullUp(sda)`. A part that merely looks like one (a resistor to a supply) gives the warning
  `erc.obligation_implicit` with a fix that adds the `purpose` call. Like every warning its level can be set per project,
  so imported designs are not flooded.
- Modules can state purposes for their insides (a regulator block declares its capacitors as `Bulk` and
  `Decoupling`), so most designs write few of them by hand.

*Closeness is a quantity with a preference.* It is not binary, so it is not a check but a distance with a bound and a
wish, exactly like any other prefer (@intent): between two pads, a pad and a pin, a part and a net, or the area of a
current loop. These are relations between placeables (@nextaffinity):

```zap
near(c_vdd, u1.vdd, max: 3mm, prefer: lower)
loop(c_vdd, u1.vdd, prefer: lower)              // the area over the pin and its return
apart(l_sw, adc, min: 10mm)                     // the negative form
compact(psu, prefer: lower)                     // a whole module
```

- Purposes imply them (`Decoupling(of)` implies the first two), so a marked design is laid out sensibly without any
  further statement.
- *Placement* and *routing* read them as weighted objectives through the solver port: hard bounds (`max: 3mm`) become
  constraints, `prefer` becomes the cost. Automatic placement puts a decoupling capacitor at its pin before anything else.
- *Checks* report violated bounds as errors (`layout.relation`), at the purpose or relation that asked; the board view draws
  the relations like a ratsnest, coloured by score.
- *Reading:* hover and the inspector show "C3: decoupling of U1.VDD, 1.2 mm (good)".

#table(
  columns: (auto, 1fr),
  [Concept], [Where it lives],
  [What a net or pin is], [Meaning on the net (`is`)],
  [What a part is for], [`purpose(part, M(args))`],
  [What must exist], [Obligation of a meaning (`needs`), checked by `std::electrical::erc`],
  [Where a part belongs], [Relations with bound and preference, implied by purposes],
)
