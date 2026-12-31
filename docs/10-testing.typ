#import "lib.typ": *

= Tests and simulation <testing>

Checks (@verification) ask whether a design breaks a rule. Tests ask whether it does its job: does the divider
hit its ratio across tolerances, is the regulator loop stable, does the rail survive a load step. A design that
is treated like source code should have tests like source code: written next to the design, run on every
change, by people, by CI and by agents.


== Check or test

#table(
  columns: (auto, 1fr, 1fr),
  [], [Check], [Test],
  [Question], [Is a rule violated anywhere?], [Does this block behave as intended in this situation?],
  [Scope], [All objects a rule matches, always on.], [One module in a bench with stimulus, run on demand.],
  [Needs], [Properties and geometry.], [Behavioral models and a solver.],
  [Result], [Findings on objects.], [Pass or fail with measured values and waveforms.],
)

== Tests in the language

A test is a module of the kind `test` with the module it tests as its subject. Its body is code mode: it holds supplies
from outside, asks for a run and asserts what the run measured. Sweeps are declared, not looped: a parameter whose default
is a list runs the test once per element.

```zap
test Ratio for Divider {
  let r = operating_point(supply: [ramp(vin, from: 12V ± 5%, to: 12V ± 5%, in: 0s)])
  assert r.v(vout).min >= 3.1V
  assert r.v(vout).max <= 3.5V
}

test Startup(rise: Time = [500µs, 2ms]) for Main {
  draws(v3, gnd, 0A .. 100mA)                       // the load this test assumes
  let r = transient(stop: 6ms, step: 5µs, supply: [ramp(usb.vcc, from: 0V, to: 5V ± 5%, in: rise)])
  assert r.v(v3).reaches(3.135V .. 3.6V, by: 3ms) because "the USB of the controller needs 3.135 V, 3 ms after the plug"
  assert worst_case(r.v(v3).max) <= 3.6V because "the flash takes 3.6 V at most"
}
```

- Every module can be tested alone: a library block ships with its tests, and CI shows whether they pass. The module that
  is the root of a context is tested as that context builds it, with its arguments and patches.
- Runs are `operating_point(..)`, `transient(..)` and `ac(..)`. What they measure are members: `min`, `max`, `level(at:)`,
  `reaches(range, by:)`, `settled(within:, by:)` of a voltage, `gain` and `phase` of a frequency response.
- `worst_case(x)` finds what `x` is sensitive to and simulates at most 2^k corners of that, with k at most 5 and said in the
  result; `plan(samples: 100, seed: 7)` draws every value from its range, the same ones for the same seed,
  and `plan(alternates: true)` runs the test once more for each verified alternate of each part (@parts).
- What a design needs beyond that (loop stability, snapshots of waveforms) is not built yet.

== The analysis ladder

Cheap analyses run all the time, expensive ones on demand. Each rung needs more model data.

#table(
  columns: (auto, 1fr, 1fr),
  [Rung], [What it answers], [Needs],
  [0 Static], [Ranges against limits: voltage, current, power, logic levels (already level 2 in
    @verification).], [Properties only. Always on.],
  [1 Operating point], [DC voltages and currents; dissipation per part; worst case over tolerances.], [Ideal or
    simple models. Linear networks are solved in the core with interval arithmetic.],
  [2 AC, transient, noise], [Frequency response, loop stability, step response, ripple, startup.], [Device
    models; a SPICE engine.],
  [3 Event and mixed-signal], [Sequencing, protocols and state machines, alone or coupled to the analog
      circuit (@eventsim).], [Event models; our event kernel coupled to rung 2.],
  [4 Post-layout], [The same tests with extracted trace resistance, inductance and capacitance; voltage drop on
    planes; impedance and crosstalk of routed nets; temperature.], [Geometry, stackup, extraction; field solvers
    as extensions.],
)

Tolerances are where the model pays off. Every value in a design is already an interval, so "over tolerances"
needs no extra input: rung 1 propagates intervals directly, rungs 2 and up run corners or Monte Carlo drawn
from the same intervals, with a fixed seed so results are reproducible.

Rung 4 is what a tool with circuit and layout in one model can do and a schematic-only tool cannot: a test
written for the circuit is re-run against the routed board without being rewritten.

== Models are a realization

A behavioral model is one more thing a part states, next to symbol and footprint: facts of the facet `model`
(`std::model`).

- *Ideal models* are calls: `resists(a, b, value)`, `stores(a, b, capacitance: value)`, `induces(..)`,
  `rectifies(anode, cathode, forward: v_f, at: i_f)`, `regulates(vin, vout, gnd, ..)`, `draws(vdd, gnd, 12mA)`. The parts of
  std state theirs, with the tolerances of their parameters.
- *Vendor models* (SPICE subcircuits, IBIS for signal integrity) are to be imported files, pinned by checksum; the mapping
  from model nodes to ports is declared and type-checked (@prosim).
- *Behavioral models* with state (a controller, a protocol endpoint) come with the event kernel (@eventsim).
- A generic part simulates with the range of its parameters; once resolved, with the chosen part's
  model.

The coverage report from @verification gains a column: which instances had no model and were therefore replaced
by an ideal stand-in or left out. A passing test must say what it did not simulate.

== Behavior beyond SPICE: event and system simulation <eventsim>

SPICE answers analog questions at the level of devices. Much of what a system does is not analog: a
sequencer enables rails in order, a microcontroller talks I2C, a charger walks through states, a watchdog
resets. Simulating that at transistor level is neither possible nor useful. Chip and system designers use
event-driven simulation for it (SystemC, hardware description languages); the same idea belongs here, as a
second kind of model next to the analog one.

#table(
  columns: (auto, 1fr, 1fr),
  [Abstraction], [What is simulated], [Model is written as],
  [Analog], [Voltages and currents over continuous time.], [Equations in Zap, SPICE subcircuits, vendor
    models.],
  [Event], [Signals that change at points in time; processes that wait for events or for time. Logic,
    protocols, sequencing, state machines.], [A `process` in code mode or compiled code: a pure step
    function from state and inputs to new state, outputs and the next wake-up time.],
  [Transaction], [Whole operations instead of edges: "write register", "send frame", "enter sleep".
    Fast enough for long scenarios and power budgets over hours.], [Functions on interfaces (`i2c.write(addr,
    data)`), provided by the interface's library.],
  [Mixed], [Analog and event parts coupled at pins: thresholds turn voltages into events, drivers turn
    events into sources with slew rate and output impedance.], [Nothing extra: the coupling follows from the
    pin fields (logic levels, drive strength) that the parts already declare.],
)

This engine is not built, and the language has no form for it yet. The sketch shows what has to be sayable, not a syntax:

```
component PowerSequencer {
  port en_core: Logic;  port en_io: Logic;  port pgood_core: Logic;  port fault: Logic
  param t_wait: Time = 2ms .. 5ms

  model process {
    state s: Seq = Off                               // enum Seq { Off, Core, Io, Fault }
    on start        => { en_core = high; s = Core; wake after t_wait.max * 10 }
    on rise(pgood_core) when s == Core => { wait t_wait; en_io = high; s = Io }
    on wake when s == Core             => { en_core = low; fault = high; s = Fault }   // core never came up
  }
}

test power_up_order {
  let dut = MainBoard()
  analyze mixed for 50ms
  expect rise(dut.rail_core.vcc, to: 90%) before rise(dut.rail_io.vcc, to: 10%)
  expect never dut.seq.fault
  expect dut.mcu.i2c saw write(addr: 0x48) within 20ms after rise(dut.rail_io.vcc, to: 90%)
}
```

- *Semantics after SystemC, implementation our own.* An event kernel is small: a time-ordered queue,
  processes, signal updates in delta cycles. It is written in Rust (in `zap-solvers` behind the `Simulator`
  port, @ports), runs wherever the build runs, and is
  deterministic by construction (ties are broken by path order, @core). Embedding the SystemC library itself,
  a C++ framework, would buy little and cost the pure, wasm-buildable core.
- *Processes are pure.* A process is a step function; the kernel owns state and time. That keeps event models
  inside the fence of code mode, makes runs reproducible and lets a test replay or checkpoint a simulation.
- *One model, several fidelities.* A part can offer an analog model, an event model, or both; a test chooses.
  The power sequencer above is an event model, the regulators it enables are analog, and `analyze mixed` runs
  them together.
- *What it opens up:* power-up and power-down sequencing, brown-out and fault reactions, protocol traffic
  against the electrical levels and timing of the actual net (rise time from pull-up and bus capacitance),
  battery life from a day of mode changes, and the live 3D prototype of @realize driven by the same models.
- *Firmware.* A firmware's pin-level behavior can be written as a process; running the real binary is the
  emulator coupling described as a later extension in @bodies.

*Exchange with other simulators.* Models and simulators cross tool boundaries through the simulator port
(@ports), in both directions:

#table(
  columns: (auto, 1fr),
  [Direction], [Formats],
  [Out], [SPICE netlists; a behavioral description of event models for HDL and SystemC environments; a
    design or block packaged as a co-simulation unit (the FMI standard) for system simulation tools.],
  [In], [SPICE and IBIS models; co-simulation units from other tools (a motor, a thermal model, a plant) as
    components with ports; HDL blocks through an attached simulator.],
)

Which exchange formats are built, and in which order, depends on demand; the list states what the model must
not prevent. (Capabilities of the formats from working knowledge, unverified in detail.)

== Engine

#decision[SPICE engine out of process, not in the core][The `Simulator` port (@ports) defines the interface:
netlist and analyses in, results out. The core contains only the linear interval solver and the event kernel.
For rung 2 the first engine is ngspice, run out of process behind the port on the server, the desktop and in CI
(@outofprocess); the browser shows results computed by the editor server. It is C, not Rust, which is
acceptable for an isolated process behind an interface but not for the core. ngspice is mostly under a BSD
license with LGPL parts (the KLU
solver, the parameter parser); this goes into the license decision in @roadmap. A simulator of our own in Rust
is not planned: the device models are the work, not the solver.]

A simulation is keyed by netlist, models, seed and engine name and version. SPICE results are not
bit-reproducible across platforms, so they are cached and never pinned (@outofprocess): reused while the key
matches, compared with tolerances in tests, and excluded from `--determinism`. `zap test` after a small change
re-runs only the tests whose inputs changed.

== In the workflow

- *`zap test`* runs locally, in the editor server and in CI. The editor shows results next to the test and
  plots waveforms in the same viewer in the desktop and the web client.
- *CI.* Tests run on every push (`zap test`, exit code 1 unless every test passed; `--message-format json` has the
  whole report. `--ci` with JUnit for the Git host is planned). The semantic diff (@nextdiff)
  includes results: "the lowest `v3` of `Startup` went from 3.21 V to 3.14 V". A review can require green tests
  through the Git host's required checks.
- *Agents.* Tests are the feedback loop that makes agent edits trustworthy: change a value, run the tests, read
  structured results: the query `tests` has every assertion with its marks, and the waves of the nets it reads and of
  those in `probes` as times and voltages, thinned to the points that carry their form. `zap test --probe NET` does
  the same on the command line. `design.probe`, `design.clear_probes` and `view.waves` show a person a curve.
- *The tests panel* lists the tests with their runs and assertions: the outcome, what was measured, the
  cause, and the way to the statement. The waveform viewer in it, or larger as a tab of the centre, draws the nets
  the assertions read. Where a curve must not go is tinted in the color of the outcome: from `by` on for `reaches`
  and `settled`, at one time for `level`, all along for `max` and `min`. A limit on `worst_case` has a broken
  line, and so has the curve of the corner that is worst for it. The samples of a `plan` are a band from the least to
  the greatest voltage at each time, with the first sample that an assertion does not hold for as a thin line.
- *Probes in the editor.* A probe on a net of the schematic (`design.probe`) adds its curve to every test that
  simulates over time; net and curve have one color. A net without a curve says why. Probes belong to the window and
  do not change the design. Creating a test from a probe is planned.

#note[Later: the same tests on the bench][A test names stimulus and expectations independent of the engine. The
same definition can drive lab instruments against a real board during bring-up and compare measurement with
simulation. Not planned in detail; the test format should not prevent it.]

== Limits

A simulation is only as good as its models. Vendor models are missing for many parts, often encrypted or tied
to one simulator, and of mixed quality. The plan therefore treats tests as evidence with stated coverage, not as
proof, and stages them: declared expectations and rungs 0 and 1 arrive with the language core; rung 2 with the
professional phase; rungs 3 and 4 after the layout editor is solid.
