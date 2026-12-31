#import "lib.typ": *

= Vision and principles <vision>

== In one sentence

ZapDesigner treats an electrical design like a program: the source is text in a dedicated language, a compiler
turns it into schematic, layout, 3D and manufacturing data, and people (visually), programs and agents (via
API) edit the same source in the same live session.

== Goals

- *Store why, not only what.* A classic tool stores what was drawn. Here the source states intent: what must
  hold, what is preferred and for which reason (10 kΩ within 1% because of an accuracy budget; 2 mm from the
  pin; symmetric about an axis). The compiler computes the result and records it in a lock file.
- *Everything is a module.* Resistor, footprint, padstack, symbol, voltage divider, board, panel, device,
  rack: each is a pure function from parameters to a fragment of design; its kind says what it produces
  (@nextkinds). There is one means of abstraction, written in Zap or as compiled code (@levels).
- *Nothing is global, nothing is implicit.* Nets, layers and names are scoped. Whatever a component needs, it
  gets through ports, parameters or imports. A net called `GND` does not connect itself to another `GND`.
- *Specifications are a type system.* What flows over a net and what a pin tolerates are fields that only
  ever narrow; a contradiction is an error with its derivation (@spec).
- *Constructed, not moved.* Geometry is the result of constants, constraints and operations, and is rebuilt
  when something it depends on changes (@construct).
- *Complete by hand, by program, by agent.* Each of the three ways of working is sufficient alone, and all
  three write the same source through the same operations (@threeways).
- *Git is the storage.* A project is a folder of text files under Git. No database, no binary design data,
  no cloud needed; object-level diff and merge on the syntax tree come with the tool as Git drivers (`zap init`).
- *One core everywhere.* The same Rust core runs as WebAssembly in the browser, natively on the desktop and
  headless as CLI or server. Offline is the default.
- *From design to factory.* Parts, alternates, factories, panels and production runs are part of the model as
  contexts, so a design can be resolved for a production run deterministically (@production, @nextctx).
- *From pad to plant.* The same model spans scales: a board is a component of a device, a device of a rack
  (@domains). The PCB is the first domain built on a neutral kernel.
- *Professional grade.* The benchmark is Altium Designer, not a hobby tool (@gap).

== Scope and non-goals (for now)

- The first product is PCB design for small hardware teams with a software culture. The architecture covers
  electrics and electronics at every scale (multi-board device, cabinet, installation); those scales follow
  on the same core.
- 3D: sketches, generated bodies, visualization, visual state and interaction now; full solid modeling later
  (@solid).
- Simulation: range checks and operating point in the core; SPICE as an attached engine out of process (@testing). No field
  solver of our own.
- No hub or Git host for now; local folders and Git (@hub).
- No FPGA synthesis, no chip flow, no architectural CAD: attached or imported.

== The basic decisions

#table(
  columns: (auto, 1fr, 1.2fr),
  [No.], [Decision], [Where],
  [1], [Own language *Zap*: a declarative design mode and a fenced code mode in one statically typed language;
    heavy algorithms as compiled Rust.], [@language, @host],
  [2], [Text is the only source; the UI writes text; results live in a lock file.], [@architecture],
  [3], [Fields with must, prefer and origin; narrowing by intersection; one resolver in separate phases.],
    [@spec, @phases],
  [4], [Modules are pure functions producing fragments with typed facets; patches (`default`, `override`,
      `transform`) change their output from outside in one fixed order.], [@fragments, @nextrules],
  [5], [Geometry as constrained sketches, constructed copper, bound layer roles.], [@layout],
  [6], [Parts, targets, production runs and panels in the same model as contexts; search and optimisation
      results (placement, routing, selection) pinned in the lock.], [@parts, @production, @pinned],
  [7], [One editing layer of operations and one transaction journal for UI, disk, API and MCP; sessions on an
      editor server; write-through to disk and three-way merge on the syntax tree.], [@sessions, @nextfs],
  [8], [Everything in Rust, built from replaceable parts behind ports.], [@rust, @ports],
  [9], [Interop through a neutral intermediate model.], [@interop],
  [10], [The language and the core: medium-neutral connections, modules with facets, contexts as the one
    place of variability, one solver contract with pinned results, simulation as tests; a query core and one
    build graph; a small grammar with a big std; geometry as values; rules in Zap. No compatibility before
    1.0.], [@corerebuild, @nextlang],
)

== How to read this document

#table(
  columns: (auto, 1fr),
  [Chapters], [Content],
  [@vision, @prior], [Why, and what exists already.],
  [@core], [What is frozen for the first edition. Short; refers forward.],
  [@language, @spec], [The language and the field system: the model everything else uses.],
  [@parts, @production], [Real parts, sourcing, factories, builds.],
  [@layout, @bodies], [Geometry in 2D and 3D.],
  [@verification, @testing], [Checks and tests.],
  [@architecture, @sessions, @interop, @hub], [How the software is built and used.],
  [@domains, @gap, @roadmap], [Scales beyond the board, distance to Altium, roadmap and decision register.],
    [@corerebuild, @next, @pro], [The core, the language and the professional gaps: the design in depth.],
  [@langdecision], [Appendix: how the language decision was reached.],
)

== Terms

#table(
  columns: (auto, 1fr),
  [Term], [Meaning],
[Module], [A pure function with parameters and ports that produces a fragment. Its kind (`module`, `component`, `package`,
    `board`, ..) says what it may produce (@nextkinds).],
  [Component], [A module of the kind for physical parts: its ports are pins, it has one BOM line and one designator.],
  [Instance], [One use of a module, identified by its path, e.g. `board.psu.r_hi`.],
  [Port], [Named connection point of a module: a net, an interface, or a collection of them.],
  [Interface], [Named group of nets with roles, e.g. `I2C` with `sda` and `scl`.],
  [Field], [A typed property of a net, interface or instance, with the layers must, prefer and
    origin.],
  [Meaning], [A named property of nets and pins (`meaning`, `is`, `can`), with what it implies (@meanings).],
  [Fragment], [What a module produces: a bundle of facets (circuit, schematic, layout, body, doc, model).],
  [Patch], [Changing a module's output from outside: a selector plus an operation (`default`, `override`,
    `transform`), applied in one fixed order (@nextrules).],
  [Phase], [The point at which a value is known: parameters, fields, selection, geometry, analysis.],
  [Resolver], [The engines that narrow fields and choose among what is left open.],
  [Lock], [The directory `zap.lock/`: recorded results (parts, choices, solver output) per subject and input hash.],
  [Target], [A factory, line and stock as a value that a design is resolved for; set by a context.],
  [Build], [A design built in one context: its root, fitted parts, target and quantity.],
  [Production stage], [A step of manufacturing (fab, assembly, hand) with its own sourcing and outputs.],
  [Run class], [When a computation runs: live, background or explicit (on demand).],
  [Session], [An ongoing edit of a working state with participants (people, agents, the disk, the CLI).],
  [Editor server], [The process in which a session runs.],
  [Context], [The one place of variability: a value of the std struct `Context` that chooses the root, marks
    parts fitted or not fitted and sets production settings (fab, assembler, stock, quantities, designator
    scope). A variant is a context (@nextctx).],
  [Fact], [A value returned by a std call (`place(..)`, `zone(..)`, `purpose(..)`) that a module contributes
    to its fragment.],
  [Pinned result], [A search or optimisation result (placement, routing, selection, ..) recorded in the lock per
    subject and input hash, reused or re-solved with least change (@pinned).],
)
