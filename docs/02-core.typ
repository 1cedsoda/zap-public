#import "lib.typ": *

= Core commitments <core>

Most of this concept can change after the first release. The points in this chapter cannot: files, lock
files, paths, layouts and packages will depend on them, and changing one later means migrating every design.
They are therefore fixed now, each with the reason it is hard to retrofit. Where another chapter is looser,
this chapter wins. Terms are introduced in @language and @spec.


== Declarations are unordered

Inside a module, design-mode statements are a *set of declarations*, not a sequence. Their order in the
file has no meaning; the compiler orders by dependency (@construct). Cyclic definitions are an error.

- This is what lets the formatter sort objects by path, lets two people add things without conflicts, and
  lets the UI insert a line anywhere.
- Where order is meaning (non-commuting shape operations), it is written as one explicit chain on one object
  (`shape.union(..).cut(..)`), never as the order of separate statements. The one exception are the transforms
  of a scope, which run in source order (@patches); two that match the same object give a warning.
- Code mode is sequential inside a function body, but a function is pure, so its internal order is invisible
  from outside.

_Hard to change later because_ every file, diff and merge assumes it.

== Identity is the path, and collections may be keyed

Every object is identified by a path of names from the project root. Nothing else: no counters, no UUIDs, no
reference designators as identity (designators are a derived label).

Indexed arrays have a known weakness: inserting an element in the middle renumbers everything after it, and
every layout entry and override that referred to an index now points at the wrong object. So there are two
collection forms, and the choice is part of a design's API:

```zap
let led: [Led; n] = Led(color: Red)                       // positional: for truly uniform repetition
let chan: {Ch: Channel} = Channel()                       // keyed by an enum or a list of names
let tap: {["in", "mid", "out"]: TestPoint} = TestPoint()  // paths: tap["mid"]
```

- Keyed collections are the default advice for anything a person will refer to individually. Removing or
  adding a key touches only that key.
- In code mode every created instance gets an explicit key; there is no implicit numbering.
- Renames and moves are tracked by `moved` statements, which the tools write.
- Iteration over any collection is in key order, always, so results never depend on insertion order.

_Hard to change later because_ layouts, overrides, lock files and reviews all store paths.

== Phases: what can depend on what <phases>

A value has a *phase*, the earliest point at which it is known. Later phases may read earlier ones freely.
The reverse needs an explicit marker and costs a rebuild round.

#table(
  columns: (auto, 1fr, 1fr),
  [Phase], [Known here], [May decide],
  [1 Parameters], [Literal values, arguments, imported data.], [Structure: which instances,
    ports, collections and choices exist.],
  [2 Fields], [Narrowed fields after propagation across the design.], [Findings; values of other fields.],
  [3 Selection], [Chosen parts, chosen arms of open choices, values picked inside ranges.], [Footprints,
    structure of the chosen arm.],
  [4 Geometry], [Solved positions and shapes.], [Constructed copper, panel, mechanical findings.],
  [5 Analysis], [Extracted and simulated values.], [Findings; nothing structural.],
)

- The type system tracks the phase. Using a phase-2 value where structure is decided is a compile error
  that says so, with the fix: declare the parameter `resolved` (@levels) and accept the extra round.
- Rounds are bounded by a fixed small number, and a design that does not settle is an error. There is no
  open-ended fixpoint over the whole design.
- Each phase is a separate engine with its own guarantees: propagation only narrows and always ends;
  selection searches finite sets under a budget; geometry starts from the previous solution. They are not
  merged into one solver. How propagation terminates with exact numbers is @termination.

_Hard to change later because_ it defines which programs are legal and what "the same result" means.

== Fields form one lattice

Every field has the layers must, prefer and origin (@intent). The rules for combining them are fixed:

- *Must* combines by intersection. Order of statements never matters. Empty is an error.
- *Prefer* is a score function over the hard set (@intent). For one field it combines by nearest scope: the
  innermost statement wins, and a preference outside the *must* of its own statement is clipped to it with a lint.
- *Origin* is accumulated, never overwritten.
- Values are replaced, never narrowed, only by patches: `default` (what a parameter without an argument gets),
  `override` (a path or a query) and `transform` (a selection), in a module, a derived module or a context, with
  one fixed order (@patches); each is recorded as such. A patch does not lift a *must* bound of the design. A
  waiver changes no value: it suppresses one finding, with a reason.
- `assert` only checks; it never narrows.
- Settling ends by a step bound per cycle, not by rounding (@termination).
- Relations between fields come from a closed set of operations, each with defined behavior in both
  directions. A library cannot add a new kind of relation without a compiler change; it can combine the
  existing ones freely.

_Hard to change later because_ every check, every part and every stored resolution relies on these rules.

== Connecting

- `connect a, b` states that its operands are the same net. It is symmetric and unordered; connecting interfaces
  connects members by name and unifies their fields. The body of a `net` and the port block of an instance say
  the same thing in the place where it reads best.
- A net is identified by the set of pins it joins. Its *name* is derived by a fixed rule: the name declared
  in the outermost scope that names it; among equals, the first in path order. The rule is deterministic,
  so net names in layout, rules and outputs do not flip when an unrelated line is added.
- Two named nets of one module that end up connected are reported (`net.merged`), unless a statement of that
  module connects them by name. This is what replaces global net names: a short is never created by a
  coincidence of names, and never silently by a merge.
- There is no `null`, no implicit net and no default connection. Absence is `Option`. Every port of an instance
  is matched: connected, assigned, or marked `nc` (`_: nc` for the rest). One that is not is the error
  `connect.unmatched`.

_Hard to change later because_ connectivity is the meaning of every design.

== Numbers


#table(
  columns: (auto, 1fr),
  [Kind], [Representation],
  [Literals in source], [Exact decimals. `0.1mm` is one tenth of a millimeter, not a binary approximation;
    what the user typed is what is stored and printed back.],
  [Geometry], [Integer nanometers (64-bit) for every stored and solved coordinate, in every domain. That
    covers a building at nanometer resolution. Angles are exact rationals of a turn, so 90° rotations
    compose without drift.],
  [Quantities and ranges], [Exact rationals for literals and what `+`, `-`, `*`, `/` and whole powers make of
    them: `5V ± 5%` lies in `<= 5.25V`, and `1V / 3 * 3` is `1V`. Roots, logarithms and trigonometry give an
    interval of two 64-bit floats rounded outward, so a range never loses a value it should contain
    (@exactnumbers).],
  [Elementary functions], [Our own implementation, bit-identical on every platform (@architecture).],
  [Counts and indices], [Integers; no implicit conversion between integers and quantities.],
)

Every non-ASCII notation has exactly one ASCII spelling with the same meaning (`±` as `+-`, `Ω` as `Ohm`, `µ`
as `u`, `°` as `deg`, `°C` as `degC`; the full table is section 2.3 of `spec/spec.md`), so a design can be
typed on any keyboard and by any agent. The formatter keeps the user's spelling by default and can rewrite to
either; a project can require ASCII (`[style] spelling = "ascii"` in `zap.toml`, lint `style.non_ascii`).

_Hard to change later because_ hashes, lock files and "nothing changed" all depend on bit-identical values.

== Frames

Every component has its own coordinate frame. Geometry is always relative to the owning component, and a
placement is a transform from child frame to parent frame. Sketches lie on planes, planes sit in 3D frames,
so a board, a board inside a device and a device inside a cabinet nest without conversion. There is no
global origin in any source file.

_Hard to change later because_ every coordinate in every file is written in some frame.

== Files

A module's circuit and each of its other facets are one logical unit in files of the same language: `x.zap`
for the circuit and `x.<facet>.zap` for every further facet (`x.sch.zap`, `x.pcb.zap`, `x.mech.zap`, ..,
@files, @facets04). The split is fixed because the facets change at different rates and are reviewed by
different eyes: a layout session must not produce a diff in the circuit file, so the circuit file holds no
layout facts. The formatter can split a file that mixes them.

The lock, the directory `zap.lock/`, is the only place for results (resolution, selection, solver output); every
solver result is pinned there, one file per solver and subject (@pinned). Source contains intent and constants.
Derived data is a cache and never committed.

== Kernel and library

The compiler knows as little as possible. This boundary decides what users can extend without us.

#table(
  columns: (1fr, 1fr),
  [In the kernel (fixed, versioned by edition)], [In libraries (ordinary Zap packages)],
  [Values, structs, enums, collections, functions, the two modes], [Dimensions, units and prefixes],
  [Fields with must, prefer, origin; the closed set of relations], [Connection kinds (`Net`, `Fiber`),
    interfaces, meanings],
  [Modules with their kinds, ports, fragments, paths, phases], [The kinds `module`, `component`, `board` and the
    others; every actual component, footprint generator, symbol style],
  [The facet kinds and their data model], [Layer roles, stackups, contexts, fab profiles],
  [Sketch entities, anchors, constraint kinds], [Rules, checks, lints, panel elements],
  [Patches (`default`, `override`, `transform`), `moved`], [Waivers, notes, tasks, placements (std facts); importers' mappings, document templates],
)

The construct of the kernel is the *module*; a *kind* says which facets it may produce. The grammar is small, and
most of what a design states (`place(..)`, `require(..)`, `note(..)`) is a call of a std function that returns a
fact. The PCB domain is a library on this kernel. If something about boards has to be built into the kernel to
work, that is a design error to fix, because the next domain would need the same favor.

== Three ways of working, one tool <threeways>

The tool has to be complete in each of three ways of working, alone, without the other two:

#table(
  columns: (auto, 1fr, 1fr),
  [Way], [The user], [Must never be forced to],
  [By hand], [Draws schematics, places and routes with mouse and keyboard, fills in forms, clicks through
    checks. A whole product can be made without reading or writing a line of Zap.], [Open a text editor,
    know the language, or run a command line.],
  [By program], [Writes Zap and Rust, generates designs, runs `zap` in scripts and CI.], [Open a window or
    click anything. Every result is available headless, as files and structured data.],
  [By agent], [An AI works alone or beside a person, through the API or MCP, in a session.], [Guess from
    pictures. Everything it needs comes as structured data: source, model, findings with derivations, test
    results; images are an extra.],
)

What makes this possible is one rule with four parts:

- *One source.* All three produce the same `.zap` files. A design made by hand is ordinary source with
  constants; a generated design is ordinary source with logic. They can be mixed freely in one project, and
  a design can move from one way to another: start by hand and parametrize later, or generate and finish by
  hand through overrides.
- *One set of operations.* Every capability is an operation in the core with typed arguments, and the
  three ways are three front ends to it: a tool in the UI, a statement or command in text, a call in the
  API. The UI holds no logic of its own (@sessions). An operation that exists for one front end and not for
  the others is a bug.
- *One stream of feedback.* Findings, derivations, coverage and test results are data first and rendered
  second, so a person sees a marker on the board, a script gets an exit code and a report, and an agent
  gets the same structured finding.
- *One form for every concept.* Each language concept has a visual form and each visual action has a text
  form: a field is a row in a property panel, a constraint is a glyph on the geometry, a `when` guard is a
  tab of settings, a keyed collection is a table, a context is a form, a transform is a node between two
  blocks. Hand users meet the concepts as panels, not as syntax, and only as far as they use them.

Consequences for the design of Zap: the common case must be expressible without logic (so the UI can write
it), names must be generated sensibly when a hand user gives none (and be renameable), defaults must make an
empty project buildable, and nothing may exist only as a gesture or only as text.

== Versioning

- *Before 1.0 there is no compatibility.* Until 1.0 is declared, every 0.x language version may
  break anything: no editions, no deprecations, our own repository is migrated in one step (@next10). The
  rules below apply from 1.0 on.
- A project names its *edition* of the language. The compiler supports old editions, and `zap fix` migrates
  source between them. Syntax and defaults change only at editions.
- The IR schema and the lock file format carry versions and are migrated forward automatically.
- Packages follow semantic versions with a mechanical rule from the lattice: accepting more or providing
  less is breaking in one direction, the reverse in the other, and the compiler computes which from the
  specs of two versions.

#decision[These points are frozen for the first edition][Unordered declarations; path identity with keyed
collections; five phases with tracked dependencies; one field lattice with a closed set of relations;
symmetric connection with derived net names and every port matched; exact rationals, integer nanometers and
outward-rounded floats; nested frames; the file split by facet with results only in the lock; a small kernel,
whose construct is the module, with domains as libraries; designators derived per context and scope, never
identity; completeness by hand, by program and by agent; editions.]
