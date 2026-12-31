#import "lib.typ": *

= Core rebuild <corerebuild>

The foundation of language 0.4 and why it is built this way; @next builds the product on it. The core of 0.3 worked, but it had grown by
retrofits, and each was a tax on every later change:

- Incremental elaboration was added afterwards: instance subtrees replayed, settled clusters
  kept, a prefilled persistent design patched in place. It is correct (a differential test compares every step
  with a cold run) but intricate, and every new statement must be taught to it.
- Each front end has its own pipeline: `zap check`, the editor, the language server, the exporters and the
  agents assemble lock, target, board and checks in their own way.
- The grammar has a dedicated statement for almost every concept (`place`, `zone`, `track`, `route`,
  `outline`, `spec`, `for`, `affinity`, `note`, `todo`, `waive`, `label`, `wire`), so every concept needs
  parser, evaluator, formatter, write-back and incremental support.
- Geometry is Rust: footprint families and schematic symbols are generators in `zap-footprint` and `zap-sch`,
  so a user cannot read or change them in Zap.
- Every solver stores its result its own way: part selection in the lock, designators in the lock, the board
  layout in an exact-only cache, the schematic arrangement not at all.
- Numbers: tolerance literals needed a special exact path, and 1/3 is not representable.
- About fifty crates, many with one consumer, and a layer table of fifty rows.

This chapter replaces those parts by nine changes and five abstractions that hold them together.

== The abstractions

#table(
  columns: (auto, 1fr),
  [Abstraction], [Meaning],
  [Medium-neutral connections], [The kernel knows connection kinds, ports and connections, not electricity.
    Electrical design is one std module (`std::electrical`: `Net`, pins, netlist, ERC); fluid, mechanical and
    thermal media follow as std modules on the same kernel (@domains). The kernel keyword `net` declares a
    connection point of the enclosing module kind's default connection kind (@kernel04); only std says what
    an electrical net is.],
  [Modules with facets], [A module produces a fragment with typed facets: `circuit` (instances and
    connectivity per medium), `schematic`, `layout`, `body` (3D), `doc`, `model` (simulation) and the derived
    `bom`, each written in its own file `x.<facet>.zap` (@facets04). Kinds are facet signatures (@nextkinds);
    views render facets; outputs are queries over facets.],
  [Contexts are the one place of variability], [A context is a value of the std struct `Context` and does
    exactly three things: it chooses the root (with its patches), marks parts fitted or not fitted, and sets
    the production settings (fab, assemblers, stock, quantities, designator scopes) (@contextsem). A variant
    *is* a context; there is no `variant` keyword. `zap.toml` keeps only project metadata and settings (@zaptoml) that
    are not design (package, dependencies, default context, i18n source, limits, trust, lints, editor).],
  [One solver contract], [Every solver (placement, routing, schematic arrangement, part selection,
    designators, quotes, panel nesting, interactive shove and pin-swap proposals) has the same shape: inputs,
    the previous result, objectives and hard bounds in; result, derivation and conflicts out. Any solver is
    replaceable, also by an external process or an AI, because its result is verified, never trusted, and then
    pinned or accepted into the source (@pinned). Deterministic generators (pours, teardrops, stitching) are
    not solvers but derived queries (@solverrule).],
  [Simulation is a test facet], [A `test` module states stimuli and assertions over a design like a unit test.
    Analog tests run through a SPICE engine behind a port (ngspice out of process, models from the `model`
    facet); digital tests through an event-driven engine later. `zap test` runs them like any test (@testing).],
)

== 1. An incremental query core <querycore>

*Design.* Elaboration becomes a set of pure, memoized queries over immutable inputs, the way Typst compiles:

#table(
  columns: (auto, 1fr),
  [Query], [Result],
  [`parse(file)`], [Lossless tree and the file's declarations.],
  [`signature(module)`], [Parameters, ports, outs, kind; hashed. A caller depends only on this.],
  [`elaborate(module, args)`], [The fragment of one instance: child instances with *local* ids (paths
    relative to the instance), local connections, relations, facts, diagnostics with relative spans. `args` are
    the evaluated phase-1 arguments plus relation stubs to the caller's fields.],
  [`design(context)`], [The instance tree, assembled from fragments by path in a persistent map.],
  [`nets(context, medium)`], [Union-find over the fragments' port bindings; incremental by fragment delta.],
  [`settle(cluster)`], [Field propagation per cluster of related fields.],
  [`check(rule, scope)`], [Findings of one rule on one scope (@rulesinzap).],
  [`facet(context, kind, view)`], [Schematic, board, 3D scenes; outputs (@buildgraph).],
)

- Memoization with `comemo` : each query is a `#[memoize]` function over tracked
  inputs (files, std, lock, snapshots through the `World` port). An edit invalidates exactly the queries whose
  tracked reads changed; an instance whose module and arguments did not change returns its fragment from the
  cache, whatever happened around it.
- Stable ids: a fragment's objects are identified by local paths; the full path is the instance path plus the
  local path. Nothing else is identity (@core).
- A differential test is the oracle of the query core: every query result after
  an edit sequence equals a cold run, on the corpus and the generated large designs.
- *Facet files.* A facet file `x.<facet>.zap` (`x.pcb.zap`, `x.sch.zap`, ..) contributes its facts to the root
  module of `x.zap`; `parse(facet file)` is a tracked input of `elaborate` of that module only. Write-back puts
  presentation facts (placement, tracks, zones, labels, expansion, colours) into the facet file and everything
  else into the module body (@transactions).
- *No persistent query cache in 0.4.* The cache lives in memory; cold open is budgeted and measured
  (@perfbudgets). If the budget fails, the fallback is a disk cache keyed by toolchain version and input hashes.
  Compiled WebAssembly is cached on disk by (module hash, `wasmtime` version, configuration hash).

*Crates:* `zap-lang` (queries), `zap-model` (fragments, facts). *Risk:* propagation crosses
fragments, so `settle` per cluster must find its clusters cheaply.

== 2. One build graph <buildgraph>

*Design.* There is one compilation: a `Build` is the query database plus a context. Everything is a query on
it, and every front end is a client:

```
zap check / export / doc / quote  ─┐
editor server (UI, live view)      ├──▶  Build { world, context }  ──▶  queries: design, nets, findings,
language server, MCP, HTTP API     │                                    scenes, gerbers, bom, cpl, docs data,
tests, benches, goldens           ─┘                                    quote, diff(rev_a, rev_b)
```

- A CLI command is a query call and a writer: `zap export --context Proto` asks `gerbers`, `drill`, `bom`,
  `cpl` and writes files; nothing in `zap-cli` assembles lock, target and board.
- The editor server keeps one long-lived database per open context; the language server and MCP attach to a
  running server (`.zap/server.json`, @nextfs) or open their own read-only database with the same code
  (@lockowner).
- Outputs are facet queries, so the browser shows exactly the board the fab files contain (review P1).

=== The query registry <queryregistry>

Every build query is declared once, with schema-described arguments and
result, e.g. `#[zap::query(name = "nets", cost = warm)] fn nets(b: &Build, ctx: ContextRef, medium: Medium)
-> Nets`. A registry generates from it `query.nets` for the MCP tool `run_tool`, HTTP `GET /q/nets`, `zap q nets --context
Proto --json`, protocol subscriptions (as deltas), the language server's custom requests and the Typst data set
(a manifest names which queries are materialized into `out/typst/`, @nexttypst). Mutations are the one
`apply(Transaction)` (@transactions). Adding a query adds it to every interface; no tool table is written by
hand (@apisurface).

=== The command registry <commandregistry>

Every UI tool, menu entry and palette entry is a command with an id, a label, a shortcut, its arguments and what it
invokes: a registered query, an edit of the design, or something on a person's screen. The registry is in
`zap-protocol`, not in `zap-ui`, because the server and the command line read it too; icons stay in `zap-ui`. Every
command is reachable by id from MCP, HTTP and `zap command`, so every UI tool is callable by an agent. A command for
the screen goes to the editor of the person it names, which says who sent it.
The port table is the third registry (@ports).

=== One lock writer <lockowner>

`zap.lock` has one owner: the editor server while it runs (the process named in
`.zap/server.json`), otherwise the CLI under a file lock on `.zap/lock`. Other processes read the lock and report
`lock.stale` instead of writing it; a cold `zap check` never writes it; `zap solve` and `zap deps update` attach
to the running server or take the file lock. Pinned results are written when their build settles, one write
per transaction, never per keystroke. Under Git merge the lock merges per pin file (@pinlock, @gitmerge).
*Built:* the operating system's lock on `.zap/lock` (`zap::server::owner`), held by the server while it runs
and by `zap lock` for one write; it ends with its process. `zap lock` beside a server writes through the session.

=== Scope of the change

*Replaces* the per-front-end pipelines in `zap-cli`, `zap-editor`, `zap-lsp` and `zap-target`, and the
hand-written MCP tool list. *Crates:* `zap-build` (new, from `zap-target`; also the one `Project::discover`, today
duplicated in `zap-cli` and `zap-desktop`). *Risk:* low; the work is moving code to one place.

== 3. Small grammar, big std <smallgrammar>

*Design.* The kernel grammar keeps only what needs the compiler; the complete list is @kernel04 (declarations,
the body statements `port`, `net`, `let`, `connect`, relations, `assert`, `out`, `when`, `match`, `with`,
`default`, `override`, `transform`, `moved`, `gen`, `sketch`, and code mode). Everything else is a *call of a
std function that returns facts*. Facts are values of std types (`Placement`, `Zone`, `Track`, `Route`,
`Requirement`, `Purpose`, `Relation`, `Note`, `Waiver`, `Label`, ..); when a call or `let` emits them, what
identifies them and how facts of parent and child combine is @facts. A fact that something must refer to is
bound with `let`; its path is the name.

#table(
  columns: (1fr, 1fr),
  [0.3 statement], [0.4 call],
  [`place c at (1mm, 2mm) rot 90deg on bottom locked`], [`place(c, at: (1mm, 2mm), rot: 90deg, side: bottom,
    locked: true)`],
  [`place c near u1.vdd within 2mm`], [`near(c, u1.vdd, max: 2mm)` (@relations; `place` takes only a pose)],
  [`outline fits parts + 1mm radius 2mm`], [`board_outline(fits(parts, margin: 1mm), radius: 2mm)`],
  [`zone gnd on top clearance 0.3mm thermal(..)`], [`let gnd_top = zone(gnd, on: top, clearance: 0.3mm,
    connect: thermal(..))`],
  [`track vin: a -> b -> c auto width 0.5mm`], [`let vin = track([a, b, c], width: 0.5mm)`],
  [`route all auto width 0.2mm`], [`route(all, width: 0.2mm)`],
  [`spec vin { require voltage: 2.5V .. 6V because ".." }`], [`require(vin, voltage: 2.5V .. 6V, because:
    "..")`],
  [`spec vin when s == V3_3 { .. }`], [`when s == V3_3 { require(vin, ..) }`],
  [`spec vin { require abs_max voltage: <= 6.5V }`], [`require(vin, voltage: <= 6.5V, level: abs_max)`],
  [`spec Usb2Data { .. }`, `tag`, `class`, `rule`], [meanings and query values (@meaningsem)],
  [`provide I2C { .. }`, `mcu.require(I2C)`, `pin a = b`], [`can` sets on ports, `assign(mcu, I2C)`,
    `pin(a, b)` (@meaningsem)],
  [`let r = R(..) { .. } for PullUp(sda)`], [`let r = R(..) { .. }` and `purpose(r, PullUp(sda))`],
  [`affinity a ~ b: <= 3mm prefer lower`], [`near(a, b, max: 3mm, prefer: lower)`],
  [`note at fb "text"`, `todo(charlie, due: ..) at x ".."`], [`note(fb, "text")`, `todo(x, "..", who:
    charlie, due: ..)`],
  [`waive assert.undecided at x because ".."`], [`waive("assert.undecided", at: x, because: "..")`],
  [`label boot as in` (schematic file)], [`label(boot, style: input)`],
)

- *Why `moved` stays a statement:* it names paths that no longer exist, which no ordinary expression can. The
  kernel keywords (`default`, `override`, `transform`, `with`, ..) stay keywords because they change how other
  statements are evaluated (@patches, @ambient); a fact call only adds facts.
- *Write-back* gets simpler: the UI edits call arguments (one kind of node) instead of a dozen statement forms;
  `zap-ops` needs one "set argument" operation for all of them.
- *Rejected:* attributes (`#[purpose(PullUp(sda))]` on a `let`) as a second form next to calls; one form is
  enough, and the formatter keeps a call whose first argument is one instance under that instance's `let`.

*Replaces* about fifteen statement forms in grammar, parser, evaluator and formatter. *Crates:* `zap-syntax`,
`zap-lang`, std. *Risk:* calls are more verbose than the terse statements (`place(c, at: ..)` against `place c
at ..`). Accepted: the UI writes most of them, and agents read named arguments better than positional words.

== The semantics of language 0.4 <langsem>

This section states the decisions behind language 0.4; the normative text is `spec/spec.md`, which follows it. It states each mechanism once; @nextlang, @nextctx and the older
chapters refer to it. Where an older chapter (@language, @spec) differs, this section wins.

=== Kernel inventory <kernel04>

The kernel is what the compiler must know; everything else is std (@core "Kernel and library").

#table(
  columns: (auto, 1fr),
  [Group], [Kernel forms],
  [Declarations (file level)], [`use`; module declarations with a kind (`module`, `component`, and the std
    kinds of @nextkinds) and header parameters; `module M2 = M with { .. }` (derived modules, @patches);
    `context` (@contextsem); `interface`; `struct`, `enum`; `fn`; `dim`, `unit`, `prefixes` (the forms are
    kernel, the contents library); `meaning` (@meaningsem); `kind` (std declares kinds with it,
    @nextkinds); `extern`, which binds a declaration to a WebAssembly export: `extern module M(..) from wasm(..)`, `extern fn f(..) -> T from wasm(..)`, later `extern solver` (@nextwasm).],
  [Body statements], [`port`, `net` (with bodies), `let` (instances, values, facts, unpacks, collections),
    `connect`, relations (`=`, `in`), `assert`, `out`, `when`, `match`, `with` (ambient bindings,
    @ambient), `default`, `override`, `transform`, `moved`, `gen`, `sketch`; any other statement is a call
    (@facts).],
  [Header and attachments], [`title` (@nexttext), `is` (meanings), `can` (pin offers), doc comments,
    `because`.],
)

- *`net`.* The keyword declares a connection point of the module's default connection kind; `net x: Fiber`
  declares one of another kind. The default kind is a property of the module kind (std declares `Net` from
  `std::electrical` for `module`, `component` and `board`), so the kernel itself still knows no
  electricity.
- *Not in the kernel:* `place`, `zone`, `track`, `route`, `require`, `provide`, `purpose`, `near`, `waive`,
  `note`, `todo`, `label`, `designate`, `pin`, `assign`, `finding`: std functions returning facts.
  `translations` is a std kind whose body is data (@nexttext).

=== Facets and facet files <facets04>

A module produces a fragment with typed facets. The facet kinds of 0.4:

#table(
  columns: (auto, 1fr, auto),
  [Facet], [Content], [Written in],
  [`circuit`], [Instances, connections per medium, fields, relations, requirements, purposes.], [`x.zap`],
  [`schematic`], [Drawing on the module's canvas: symbol placements, labels, wire routes, styles.],
    [`x.sch.zap`],
  [`layout`], [Placements on the board, pads, copper, zones, keepouts, routes, board outline.],
    [`x.pcb.zap`],
  [`body`], [3D solids and their placement.], [`x.mech.zap`],
  [`doc`], [Notes, tasks, drawings for documents.], [`x.doc.zap`],
  [`model`], [Simulation behaviour (@prosim).], [from parts and `model` calls in `x.zap`],
  [`bom`], [BOM lines; derived from component instances, never written.], [(derived)],
)

`sketch` is not a facet: sketches and curves are geometry values (@geomvalue). Rules are facts and checks
(@rulesinzap), not a facet.

- *Files.* A module is one logical unit in up to one file per written facet: `x.zap` and `x.<facet>.zap`
  (`sch`, `pcb`, `mech`, `doc`; std may add facet files, the kernel only knows the pattern). All files of
  a module share its names: `x.pcb.zap` refers to `x.zap`'s instances and values without `use`.
- *Implied namespace.* A facet file has an implied `use` of its facet's std namespace: `x.pcb.zap` reads
  `use std::layout::*`, `x.sch.zap` `use std::schematic::*`, `x.mech.zap` `use std::mech::*`, `x.doc.zap`
  `use std::doc::*`. So `place` in `x.pcb.zap` *is* `layout::place` and in `x.sch.zap` `schematic::place`
  by ordinary name lookup; a line copied between the files resolves to the other function or fails to
  type-check, never silently changes meaning. Either can be written qualified anywhere.
- *Circuit files contain no geometry facts.* `x.zap` has no implied facet namespace; a qualified call of a
  `layout`, `schematic`, `mech` or `doc` fact in it is the error `facet.file` with the fix "move to
  `x.pcb.zap`" (`zap fmt --split` does it for a whole file). A layout session therefore never changes the
  circuit file (@core "Files").
- *Kinds without a circuit facet.* The body of a module whose kind excludes `circuit` (`package`:
  `[layout, body]`, `symbol`: `[schematic]`) is read with the namespaces of its facets; a package is one
  file.
- *Supplied facets.* A facet a module does not produce is derived or supplied from outside: a block without
  `schematic` gets a generated block symbol, a circuit without `layout` gets unplaced parts, a part without
  `model` an ideal stand-in named by the coverage report.

=== Facts: emission, identity, combination <facts>

A *fact* is a value whose type implements the std marker `Fact` (`Placement`, `Zone`, `Track`,
`Requirement`, `Provision`, `Purpose`, `Relation`, `Note`, `Waiver`, `Label`, `Designation`, ..). Consumers
(board, schematic, rules, BOM) query facts by type.

*Emission.* A fact is part of the module's fragment exactly when it is *emitted*:

+ A call statement in a module body emits every fact contained in its value (also facts inside a returned
  struct or list), once, at that statement.
+ A module-body `let` emits every fact contained in the bound value, once, at the `let`.
+ Nothing else emits. Passing an already bound fact on (`finish(pads: [p1, p2])` after `let p1 = pad(..)`)
  does not emit it again; emission is a set keyed by identity, so a fact reached twice is one fact. A `fn`
  or `gen` body never emits by itself: facts it creates are part of its returned value and are emitted by
  the module statement that receives the value.
+ In `when` and `match`, only the active arm's statements emit.

*Identity.* A fact's identity is its *definition path* (the path of the instance whose body contains the
emitting statement) plus its *call site*: the `let` name for a bound fact (`gnd_top`), else the function name
and the path of its subject (first argument) relative to that instance (`place@r_fb`; the statement keys of the merge model, @stmtkeys, are the same). Written in full:
`ch[3]#place@r_fb`, `#gnd_top` for the root. Two unbound facts with the same call site in one instance are
the error `fact.duplicate` with the fix "bind one with `let`". Identity is what write-back, the lock and
patches (@patches) address; it does not change when unrelated lines move.

*Combination.* All facts about one subject hold together: facts of a parent and of a child on the same
subject (the parent's `place(ch[3].r_fb, ..)` and `Channel`'s own `place(r_fb, ..)`) are *conjoined*, never
replaced.

#table(
  columns: (auto, 1fr, 1fr),
  [Fact family], [Conjunction means], [Conflict],
  [Requirements, provisions, layout quantities], [Intersection of the stated sets (@fieldsem).], [Empty set.],
  [Relations (`near`, `apart`, `align`, ..)], [All bounds hold; preferences add up as
    objectives.], [Contradictory hard bounds.],
  [Pose (`place`: `at`, `rot`, `side`, `locked`)], [Every stated component of the pose must agree.],
    [Two different values for one component.],
  [Designations, labels, purposes, notes], [All apply (sets); a designation is one text per subject and
    role.], [Two different texts for one subject and role.],
)

A conflict is an error *at the inner site* (the fact of the deeper instance; on equal depth, the one whose
identity sorts later), with a label at the other, and the fix: replace the inner fact by a patch at its
identity (`override ch[3]#place@r_fb { at: (14.2mm, 3mm) }`). An outer fact never silently beats an inner
one; replacing is always a written patch.

=== Patches <patches>

Every way of changing something from outside is one concept: a *patch* is a *selector* plus an *operation*,
stated in a scope and applying to the instances of that scope and below. `default`, `override`, `transform`,
derived modules, refinement, a context's `extends` and fitting are all patches; there is no other mechanism
that replaces values.

#table(
  columns: (auto, auto, 1fr, 1fr),
  [Operation], [Selector], [Effect], [Written],
  [default], [module type, optionally `where`], [Supplies a soft start value for every parameter an
    instance does not receive otherwise; never narrows, origin *Default* (@intent).],
    [`default Resistor(package: Chip(I0402))`],
  [set], [path or fact identity], [Replaces arguments of an instance or of a fact.],
    [`override ch[1].r_fb { value: 12kΩ ± 0.1% }`],
  [replace], [path], [Replaces the instance by another module with at least the same ports.],
    [`override ch[0].led = Diode(v_rrm: 50V)`],
  [fit], [path or selector], [Marks components fitted or not fitted (@notfitted).],
    [`override ch[*].led { fitted: false }`],
  [disconnect], [two connection points], [Removes a connection stated inside the target; reported
    prominently (`override.disconnect`).], [`override disconnect(t1.p, t2.p)`],
  [transform], [selector or `all`], [Rewrites the elaborated fragment by a function (@transform).],
    [`transform Capacitor where v_rated < 2 * v_applied: (c) => ..`],
)

*Selectors.* One grammar, shared with queries (@meaningsem): `T [where cond]` (instances of module `T` and
of modules derived from it), `instances where cond`, `nets where cond`, `ports where cond`, a path pattern
(`ch[*].led`, `ch[1..3]`), a fact identity (`ch[3]#place@r_fb`), or `all`.

*Order.* For one parameter of one instance the value is taken from the first of these that exists, read
from the strongest down:

+ `override` set at the instance's path; among several, the outermost scope wins (the context is outermost).
+ The caller's argument in the `let`, including the presets of a derived module.
+ `default` statements whose selector matches; among several, the *outer scope beats the inner* (a project's
  `default` beats a library module's own), and the context beats the root.
+ The declaration value in the module header (`n: Int = 4`).

Then the instance elaborates. `transform`s run on the produced output: per scope after its content is
elaborated and patched, inner scope first, then outer, in source order within one scope. A value set by a
patch is a start value or a replacement, never a narrowing: the instance's must-facts (requirements,
relations, `out` bounds) still apply to it, and an empty result is an error at the patch (@fieldsem).

*Composite forms.*

- *Derived module.* `module R1k = Resistor with { value: 1kΩ ± 1% }`: entries naming parameters are
  presets (caller level; a caller passing a preset again gets `param.preset`), entries naming paths
  (`r_fb.value: ..`, `opamp = Opa1612()`) are set and replace patches. Refinement `module Ldo3V3 =
  Ldo(v_out: 3.3V ± 2%)` is the same with presets only.
- *Context.* A context is the root plus a patch list (@contextsem); `extends` takes the parent's fields by
  struct update and its patches, then the child's patches, which therefore win.

*Errors.* `patch.no_target` (a path or fact identity that does not exist; a renamed target must be followed
by `moved`, never silently dropped), `default.ambiguous` (two matching `default`s of one scope set one
parameter), `override.duplicate` (two overrides of one path and field in one scope), `override.ports` (a
replacement lacks a port of the original), `override.out` (an `out` cannot be patched; make it a
parameter), `sealed.patch` (a patch into `sealed` internals without `waive`), `transform.unmatched` (ports a
transform leaves unmatched, reported at the transform).

=== Ambient parameters <ambient>

A module never reads its surroundings. A parameter default is a constant expression over the module's own
earlier parameters; reading anything outside the instance (`board.stackup`, a parent's net) is the error
`purity.outer_read`. What a module needs from its surroundings, it declares as an *ambient parameter*, and
the surroundings bind it explicitly with `with`:

```zap
extern module MeanderAntenna(f0: Frequency, ambient stackup: Stackup) -> [layout, body] from wasm("lib/antenna.wasm", sha256: "9f2c")

board Main() {
  let rigid = Hdi6(build_up: 1, cores: 4, finish: Enig)
  with stackup: rigid                         // for the whole body of Main and everything below
  with rail: v3_rail {                        // only for the instances in this block
    let sensor = Tmp1075() { i2c: bus }
  }
  let ant = MeanderAntenna(f0: 2.45GHz)       // stackup: rigid, from the binding
}
```

- *Resolution.* An ambient parameter takes the caller's argument if given; else the innermost `with`
  binding of that name whose block encloses the `let`, in the instantiating module or, through the instance
  tree, in any ancestor; else its declaration value; else the error `ambient.unbound`. A binding of a wrong
  type is `type.mismatch` at the `with`.
- *Visibility.* Only parameters declared `ambient` read bindings; a binding does not create names in
  scope. The inspector shows each ambient value with the `with` it came from.
- *Purity.* The resolved ambient values are part of the instance's arguments, so `elaborate(module, args)`
  stays a pure function of its inputs and is memoized by them (@querycore); a changed binding re-elaborates
  only the instances that declare that name.
- *Replaces* the 0.3 context bindings `with rail { .. }` with `implicit` ports (a module that takes a rail
  this way declares `ambient rail: Power` and connects its ports to it) and the geometric scope `with
  region(..) { set .. }` (now `default T(..) where inside(area)`).

`with` has two uses, both "with these values": as an expression, `x with { .. }` is struct update (and the
derived-module patch list); as a statement, `with name: value` binds ambient parameters. Spec attachment
(`DiffPair with Usb2Data`) is `is` (@meaningsem).

=== Broadcasting <broadcast>

One rule applies to port blocks, `connect`, fact calls and placements over patterns.

- *Shapes.* A value is a scalar or a collection with a key set: `[T; n]` has the keys `0..n`, a list
  literal `[a, b, c]` the keys `0..3`, `{K: T}` its keys; a one-axis pattern (`axis`, `along`, `polar`,
  @nextpatterns) has the keys `0..n` like `[T; n]`, a two-axis pattern (`grid`, a product `x`) tuple keys.
- *When it broadcasts.* An argument broadcasts when it is a collection of `T` and the parameter (or port)
  expects one `T`; a parameter that expects a collection (`track(ends: [Anchor])`, `align(xs: [Placeable])`)
  takes it whole. Port blocks of a collection `let` broadcast over the collection's own keys; `connect`
  operands broadcast like parameters expecting one connection point.
- *Rule.* All broadcasting operands of one statement must have equal key sets; the statement then applies
  once per key `k`, with each collection replaced by its element `k` and every scalar used unchanged. A
  scalar connected to a collection therefore joins every element. Unequal key sets are the error
  `type.broadcast_keys` listing the keys present on one side only; positional and keyed collections never
  match each other implicitly (`keys(x)` converts). `index` is the current key inside the initializer and
  port block of a collection `let`.
- *Creating instances at pattern points.* A collection is declared with the pattern's keys and then placed
  on the pattern: `let stitch: {keys(pts): Via} = Via() { p: gnd }` and `place(stitch, at: pts)`. The key
  set must be phase 1 (@nextpatterns). The 0.3 draft form `init over pattern` is removed.

=== Meanings, queries and specs <meaningsem>

Meanings (@meanings) are decided for 0.4 and absorb specs, tags and classes:

#table(
  columns: (auto, 1fr),
  [Earlier form], [0.4],
  [`role` (exclusive), `tags`], [An exclusive family of meanings; free meanings. `net v3 is Supply`.],
  [Derived tag `tag HighSpeed = nets where ..`], [Derived meaning `meaning HighSpeed = nets where ..`.],
  [`spec Usb2Data { impedance: ..; rule length <= .. }`], [A meaning with implications: `meaning Usb2Data:
    HighSpeed { require(self, impedance: 90Ω ± 10%); require(self, length: <= 150mm) }`. Layout quantities
    (`width`, `length`, `vias`, `skew`) are fields of a net's copper.],
  [`spec B extends A`], [`meaning B: A`.],
  [`d: DiffPair with Usb2Data`], [`d: DiffPair is Usb2Data`.],
  [`class PowerNets with HighCurrent = [..]`, `class Fast = nets where ..`], [Ordinary values: `let
    power_nets = [vbus, v_bat]` or `let fast = nets where frequency >= 50MHz`, then
    `require(power_nets, ..)` (broadcast, @broadcast) or `is` on each.],
  [`rule width >= ..`, `region r { rule .. }`], [`require(tracks where inside(bga_area), width: >= 0.09mm)`.],
  [Pin offers (`provide I2C { .. }`)], [`port pb7: Pin can [I2C(1).sda, Uart(1).rx, Gpio]`.],
  [Pin request `mcu.require(I2C)`], [`let bus = assign(mcu, I2C)`: a solver result (@pinned) that counts
    as a connection for exhaustive matching.],
  [Pin fixing `pin mcu.i2c.sda = pb9`], [`pin(mcu.i2c.sda, pb9)`, a fact.],
)

- *Queries are values.* `nets where ..`, `instances where ..`, `T where ..`, `ports where ..`, `pins of x`
  evaluate to collections; a named query is a `let`. The keywords `spec`, `tag`, `class` and `rule` are
  removed.
- *Meanings in use.* `is` states a meaning; a meaning's implications (requirements, relations,
  obligations) apply to every subject that has it, by conjunction (@facts). Meanings used in std samples
  (`Signal`, `Supply`, `Return`, `Input`, `Output`) are declared in `std::electrical`.

=== Fields: must, provided, required; relations and asserts <fieldsem>

Every field has the lattice layers of @core (must, prefer, origin). For electrical fields three sets are
kept apart:

#table(
  columns: (auto, 1fr, 1fr),
  [Set], [Stated by], [Combines],
  [must], [Relations (`=`, `in`), net and port bodies (`net v3 { voltage: 3.3V ± 3% }`), `out`
    initialisers, range-typed parameters.], [Intersection; narrowed by propagation (@termination).],
  [provided], [`provide(p, ..)` facts of the net's sources.], [Union over sources (amounts such as current
    add up).],
  [required], [`require(p, ..)` facts of the net's consumers; `level: abs_max` marks absolute maximum
    ratings.], [Intersection.],
)

- `provide` and `require` never narrow a field; relations always do. `std::electrical::erc` checks
  `provided ⊆ required ∩ must` per net and field. Without any provider, the net's bounded must set counts
  as provided. `require_abs_max(..)` is written `require(.., level: abs_max)`: one fact type.
- *Relations.* `x = e` and `x in r` as statements narrow both sides from a closed set of operations
  (@core). `in` is the one set-inclusion operator; as a boolean (`assert`, `if`, `where`) it tests that
  every value of the left lies in the right. `within` is removed.
- *`assert`.* `assert cond` only checks, after settling: `assert.failed` when the condition is false for
  the settled sets, `assert.undecided` when it is neither true nor false. It never narrows. A design that
  wants narrowing writes the relation (`r_lo.value / (r_hi.value + r_lo.value) in ratio`). In `test`
  modules `assert` is the same check over test results.
- *Parameters.* A parameter is a phase-1 value. A range-typed parameter is also the initial must set of a
  field of the same name, which relations may narrow; structure may depend only on the phase-1 value.
  `resolved` before the name (`resolved i_load: Current`) marks a parameter read after settling (@phases),
  at the cost of a round.
- *`out`.* An `out` is a phase-2 field of the instance, initialised by its expression as a must bound
  (origin Stated, with `because`); relations inside and outside narrow it like any field. It cannot be
  patched (`override.out`). `field` remains only in `interface` and connection-kind declarations.
- *`waive`* changes no value: it suppresses one finding, with a reason. Nothing widens a must set; values
  are replaced only by patches (@patches).

=== Code mode in 0.4 <fence04>

The fence of @codemode is redrawn for 0.4:

- *Allowed:* first-class functions and lambdas as values, also stored in data and passed to std
  functions; one lambda syntax, `(x) => expr` and `(x) => { stmts; expr }`; generic `struct` and `enum`
  declarations without traits; module-typed parameters `inner: module(sig)` with a structural signature,
  and `port ..inner` to take over the ports of such a parameter (checked per instantiation); field
  reflection only through the typed query API (`n.fields`, `T where ..`).
- *Excluded:* recursion (checked on the static call graph, including calls through function values),
  mutation, traits, macros, exceptions, I/O, string parsing, concurrency. A step budget bounds every
  evaluation and counts calls through function values.
- The std is large (facts, checks, production, i18n, geometry); the language stays small. Data that 0.3
  encoded in strings is typed: `pads: {Pin: PadId} = {vin: 1, gnd: 2, en: 3, vout: 5}`. A second source is a component
    `for` the part it can be bought for.
- Visibility: everything is public until 1.0; a package exports its whole namespace. `pub` is revisited at
  1.0.
== 4. Geometry is a value <geomvalue>

*Design.* Points, vectors, frames, planes, curves (segment, arc, circle, spline, polyline), areas (polygons
with holes), constraints and patterns are ordinary typed values in the language, with exact integer nanometre
coordinates and exact angles (@core). Operations are std functions on them: booleans (`+`, `-`, `&` on areas),
`offset`, `outline`, `fillet`, `mirror`, `rotate`, `translate`, patterns (@nextpatterns), measurements
(`distance`, `area`, `length`). Constrained geometry is a value too: `sketch { .. }` collects entities and
constraints and yields a `Sketch` whose solved form is a phase-4 value, solved by the geometry solver and pinned
like every solver result (@pinned).

The full `Chip` package, before (Rust) and after (Zap), is in @nextsamples.
- Footprints, symbols, outlines, zones, panels become modules that emit geometry facts: a `package` emits pads,
  courtyard, silkscreen and a body; a `symbol` emits strokes and pin anchors; a `panel` emits rails, tabs and
  fiducials.
- The Rust generators (`zap-footprint` families, `zap-sch` symbol generators) are rewritten as std Zap
  modules, each proven equal to the Rust output by golden geometry hashes before the Rust code is deleted.
- Escape hatch: a generator too heavy for Zap is a precompiled WebAssembly module behind the same signature
  (@nextwasm).

```zap
/// A board in an enclosure: outline from the mechanical drawing, four holes on a bolt circle, a ground fill
/// that keeps clear of the holes.
// enclosed.zap: the circuit
board Enclosed() {
  net gnd is Return
  let hole: [MountingHole; 4] = MountingHole()
}

// enclosed.pcb.zap: every name is a value; only `board_outline`, `place` and `zone` emit facts
let shell = import_shape("mech/enclosure.dxf", layer: "BOARD")            // curves, from the DXF
let edge = shell.closed().offset(-0.3mm)                                   // an area
board_outline(edge)
let bolts = polar(center: edge.centroid, d: 40mm, n: 4, start: 45deg)      // a pattern, keys 0..4
place(hole, at: bolts)                                                     // element-wise (@broadcast)
let keep = edge.offset(-1mm) - union(hole.map((h) => h.courtyard.offset(0.5mm)))
let gnd_fill = zone(gnd, on: bottom, area: keep)
```

*Replaces* most of `zap-footprint` and the symbol generators of `zap-sch`; `zap-sketch`, `zap-solve` and
`zap-poly` stay as the Rust implementation of the geometry values. *Crates:* `zap-geom`, `zap-lang`, std.
*Risk:* evaluation speed of footprints written in Zap; they are memoized per parameter set (a board uses a
few dozen distinct footprints), so the cost is paid once per edit of a footprint's parameters.

*Exactness of geometry values.* Translations, rotations by multiples of 90° and mirrors are exact on
nanometre coordinates. Other angles are exact as values (a rational number of degrees), but the coordinates
they produce are rounded to nanometres once, at construction, by the rule of @exactnumbers. Arcs are stored
as centre, radius and end points, never as chords. Geometry constructors take point values: a `Length` whose
bound is not a single value (`1mm .. 2mm`, `l.length` with a tolerance) is a type error (`type.not_exact`) except
as a sketch dimension, where the bound is a hard constraint and the geometry solver chooses the value (a
solver result, @pinned). Elsewhere `.nominal`, `.min` or `.max` is written explicitly.

=== Relations: one vocabulary for sketch, placement, routing, schematic and 3D <relations>

Every geometric relation is one std fact of type `Relation { kind, subjects, hard: Bound, prefer: Pref,
stretch }`, written as a call. The same call means the same thing whatever it relates; the consumer is chosen
by the kind of the subjects, not by the spelling:

#table(
  columns: (auto, 1fr),
  [Subjects], [Consumer],
  [Sketch entities, anchors, construction geometry], [The geometry solver (sketches, outlines, footprints).],
  [Placeables: parts, submodules, pads, pins, regions], [The placement solver (affinities, @nextaffinity).],
  [Track nodes and spans, bundles], [Routing and length tuning (@trackstorage).],
  [Symbols and labels in a schematic facet], [The schematic arranger.],
  [Bodies], [3D placement and the collision checks (@promech).],
)

#table(
  columns: (auto, 1fr),
  [Group], [Relations],
  [Distance], [`dist`, `dist_x`, `dist_y` (`eq:`, `min:`, `max:`), `near` (`max:`, soft by default), `apart`
    (`min:`), `clearance` (`min:`)],
  [Direction], [`parallel`, `perpendicular`, `collinear`, `tangent`, `angle`, `horizontal`, `vertical`, `dir`],
  [Position], [`coincident`, `on` (point on curve), `inside`, `outside`, `midpoint`, `concentric`, `fixed`,
    `same_side`],
  [Arrangement], [`align` (axis, or `shape: row | column | circle | grid`), `symmetric(a, b, about:)`,
    `distribute`, `order`, `equal`, `ratio`],
  [Groups], [`compact` (hull area of a group), `loop` (current loop area), `bundle(tracks, spacing:, order:)`,
    `profile` (an impedance profile applied to tracks, @prosi)],
  [Tracks], [`follow(t, other, offset:)`, `same_length(group, tol:)`, `skew`, `straight`, `bend_radius`,
    `max_vias`, `no_cross`],
)

- *Hard and soft.* `eq:`, `min:` and `max:` are the hard part (a must, origin of the fact), `prefer:` the soft
  part (@intent); `near` and `apart` without a bound are soft only. Every relation is also a check: a violated
  hard part is a finding (`layout.relation` with the relation's kind), the soft part is a score in the
  solver's objective (@objective).
- *Stretches.* A relation on a track may hold for a stretch between two named nodes (`between: (n_a,
  n_b)`) or inside an area (`within: area`), because a bus is parallel in the open and fans out at both ends.
- *What it replaces.* The 0.3 `constrain f(..)` statements of sketches and tracks (@sketch,
  @trackconstraint) become `f(..)`; `affinity a ~ b` and `place .. near .. within` become `near(..)`;
  `place(..)` takes only a pose (`at`, `rot`, `side`, `locked`). A relation is bound with `let` when
  something must refer to it (a waiver, a stretch).

== 5. Pinned results: one concept for all solvers <pinned>

*Design.* Every solver implements one contract:

```rust
pub trait Solver {
    const ID: SolverId;  const CLASS: RunClass;  type Input<'a>;  type Item;
    fn inputs(&self, input: &Self::Input<'_>) -> Fingerprint;
    fn solve(&self, input: &Self::Input<'_>, previous: Option<&Pins<Self::Item>>,
             objective: &Objective, bounds: &Bounds, budget: Budget) -> Solved<Self::Item>;
    fn verify(&self, input: &Self::Input<'_>, result: &Pins<Self::Item>) -> Vec<Conflict>;
}
pub struct Pin<T> { pub asked: String, pub result: Option<T>, pub unsolved: Option<String> }
```

- `Objective` is defined in @objective; `previous` is the pinned result for the same subject (@pinscope). The hard parts
  of the facts in scope (relations, requirements, rules) belong to the input, since they have to enter its hash;
  `Bounds` says which items may change (`zap solve route v3`).
- A result is a table of items by name. `asked` is a hash of what was asked for one item alone: while it is the same
  and the item still fits, a new solve leaves it exactly as it is.
- One function asks every solver (`solver::run`): it finds the pin, decides by the run class, verifies each item and
  measures the gap.

=== Source, derived query or solver <solverrule>

Every computed thing in a design is one of three kinds, and only solver results are pinned:

#table(
  columns: (auto, 1fr, 1fr),
  [Kind], [What it is], [Where its result lives],
  [Source], [What a person, an agent or an accepted proposal stated: a hand-routed track's path, a part's pose,
    a stated panel array, an accepted pin swap, auto-routed copper after a shove wrote it back.], [In the
    source files. Solvers treat it as fixed input and never move it.],
  [Derived query], [A deterministic function of its inputs with one right answer: pours, teardrops, via
    fences along a track, stitching vias on a clipped lattice, impedance widths of a profile, footprint
    geometry, DRC, reports.], [Nowhere: memoized like every query (@querycore) and recomputed when an input
    changes. Never pinned.],
  [Solver], [A search or optimisation that chooses among acceptable results, where the choice must stay
    stable across edits: sketches, placement, schematic arrangement, routing of `auto` spans, part selection
    (BOM resolve), designators, panel layout (nesting), quotes; and the interactive solvers shove and pin or
    gate swap.], [Batch solvers: pinned in the lock (@pinlock). Interactive solvers: a proposal; accepting
    it writes source (a shove of auto-routed copper writes hand points, @trackstorage; a swap edits the port
    block, @prolayout).],
)

The test is the second sentence of each row: if the same inputs could give two acceptable answers and a later
edit must not flip between them, it is a solver; otherwise it is a derived query, even when it is expensive.
There are no "pinned generators" and no "linked copies": repetition is a lattice pattern or a module that
brings its layout (@nextpatterns).

=== Run classes and the re-solve policy <runclass>

When a solver runs is its *run class*:

#table(
  columns: (auto, 1fr, 1fr),
  [Run class], [Runs], [When its input hash differs from the pinned one],
  [Live], [On every edit, within the frame.], [Re-solve with least change: the previous result is part of
    the objective, so an unrelated edit does not move what it does not touch.],
  [Background], [Automatically after edits settle; cancellable; results appear when ready.], [Re-solve with
    least change, as live.],
  [Explicit], [Only when asked (`zap solve`, a button in the editor, CI).], [Nothing is recomputed: the
    result is *stale*. Downstream reads the previous result, the editor marks what depends on it, and `zap
    check` reports `pin.stale` (a warning; an error in a context whose change class is `Frozen`).],
)

#table(
  columns: (auto, auto, 1fr),
  [Solver], [Run class], [Its input hash covers],
  [Geometry sketch], [live], [Entities, relations, dimension values.],
  [Designators], [live], [Instance set and prefixes of the scope, policy, designator assignments (keep, number new ones after the highest, never reuse).],
  [Placement], [background], [The subject's instances and footprints, relations and affinities, outline,
    stated and `locked` poses.],
  [Schematic arrangement], [background], [The module's netlist, symbols, stated positions, label rules.],
  [Routing (`auto` spans)], [explicit], [Placement result, stated copper, rules (clearance, widths, impedance
    profiles, legal via spans), stackup.],
  [Part selection], [explicit], [Demand, the hashes of candidate definitions and supply snapshots, the
    context's selection settings.],
  [Panel layout], [explicit], [Board outlines, the target's panel rules, stated array or bounds.],
  [Quotes], [explicit], [Stages with their board facts, the selection result, quote data snapshots.],
  [Shove, pin and gate swap], [live (drag) / explicit], [Not pinned: the result is a proposal (above).],
)

Every hash also includes the solver's id and version. How far a re-solve may move is bounded by the change
class of the context (@change): under `Frozen` every solver reuses and a mismatch is an error; `Sourcing` and
`Value` keep all geometry; `Geometry` and `Structural` allow least-change geometry. `zap solve --fresh route`
discards the previous result on request; the editor shows the cost gap between the pinned and a fresh result
(@nextdiff).

=== Pin scope <pinscope>

A result is pinned under its *subject*, the instance path it solves (a board, a module, a sketch, a panel, the
root for selection), together with the solver id and version and its input hash. A context does not own
results, it finds them: two contexts whose inputs to a solver are equal (same board, same stackup, same
rules) share one pinned result, so `Proto`, `Series` and `SeriesPanel` route the same `Main` once and the
panel copies carry the released copper. A context whose inputs differ (another target with other rules) gets
its own entry, and `zap check` reports `pin.diverged` when two contexts related by `base` disagree on a
board's copper. Print designators of a board subject are shared like its copper (@nextctx).

=== The lock as pinned storage <pinlock>

`zap.lock` becomes a directory with one file per solver and subject (`route/Main.toml`, `place/Main.toml`,
`arrange/Psu.toml`, `select/Main.toml`, `designators/Main.print.toml`, `quote/Proto.toml`), each with its
input hash, sorted, one line per object, so a Git merge touches only the subjects that changed. It is
committed. A conflict in a pin file is resolved by re-solving that subject with least change from either side. The 0.3 single-file format (version 1, @parts) becomes `zap.lock/parts.toml` the first time something
is written into the directory. A file has one entry per distinct input, with the contexts that use it (`used_by`), and
where a solver gives out numbers the highest one ever given (`high`). Items follow a `moved`, so a renamed part keeps its
place and its wires.

- *Partial results.* A result is pinned per item (net, instance, symbol): verified items are pinned, failed
  items are pinned as `unsolved` with their conflicts, so a router that routes 98 % of the nets or a selection
  with one unsatisfiable instance keeps the rest of the design stable, and `zap check` reports the failures.
- *Exact at the boundary.* A solver may compute in floating point. At the solver boundary its result is
  snapped to exact geometry by one declared rule: coordinates to nanometres (nearest, ties to even, as in
  @exactnumbers), angles to the exact angle the snapped end points give, arcs as centre, radius and end
  points. Verification runs on the snapped integers, so a solver keeps a margin against hard bounds; a
  violation after snapping is a conflict. Cross-platform determinism is therefore required of derived queries
  and of verification (`tools/gates.sh --determinism`), not of a fresh solve, whose result is pinned.

=== One objective type <objective>

`Objective` is one type for every solver: `cost: Money` terms (prices, fees, setup, a cost per distinct part)
plus `Σ weight · (1 − score)` over the soft facts in scope (the `prefer` parts of relations, fields and
requirements, @intent; affinities; tuning targets; least-change deviation from the previous result). A
context's `selection.rate` converts scores to money where both appear (part selection, quotes); geometry
solvers use scores only. Lexicographic order ("lead time first, then cost") is not supported: a profile that
wants it states a large weight. Verification of an external result recomputes the objective and reports the
gap against the pinned one.

=== Replaceable solvers and words

- *Replaceable.* A company solver, an external program or an AI proposes a result through the same contract
  (an external solver runs as a separate process in the explicit run class; I/O only in the app layer). The
  result is accepted only after verification: hard bounds hold and the checks pass, item by item as above.
- *Words.* A *pinned result* is solver output in the lock. A *designator assignment* (`designate(..)`)
  fixes one designator in a scope. A *locked* placement is one the placer may not move (`place(.., locked:
  true)`). *Frozen* is the strictest change class. None of these is a source constant, and a source constant
  is never "pinned".

Exactness holds for a given input, and the input now includes the previous result. *Crates:* `zap-solvers`
(contract, store), `zap-build` (pin files, @pinlock). *Risk:* least change keeps bad solutions; `--fresh` and a shown
cost gap against a fresh solution are the countermeasures (@nextdiff).

== 6. Exact numbers <exactnumbers>

*Design.* A quantity's bounds are either *exact* (a rational, from literals and exact operations) or
*approximate* (an outward-rounded float interval, from real arithmetic):

```rust
pub enum Bound { Exact(Rational), Approx(Interval) }    // Rational: i128 / i128, normalized
```

- Literals (`0.1mm`, `5V ± 5%`, `1/3`) are exact. `+`, `-`, `*`, `/` and integer powers of exact values stay
  exact; `sqrt`, `log`, `exp`, trigonometry and non-integer powers give approximate intervals; an exact
  operation that would overflow `i128` falls back to an approximate interval and says so in the derivation.
- Comparisons and narrowing on exact bounds are exact (`5V ± 5%` is within `<= 5.25V` with no special case).
- Geometry stays integer nanometres: an exact rational length is converted by one rounding rule (to nearest,
  ties to even), and an inexact conversion is visible in the derivation. This conversion at the geometry
  output is the only place where a value is rounded to a grid.
- *Units.* Unit scales and SI prefixes are exact rationals (`p` is exactly 10^-12, `mil` exactly 254/10^7
  m); affine units (`degC`) convert exactly; logarithmic units (`dB`, `dBm`) give approximate bounds.
- *Ranges and coordinates.* A geometry argument needs a point value (a zero-width range). A wider range
  there (`at: (1mm ± 0.1mm, 0mm)`) is the error `type.not_exact` with the fix `.nominal`.

=== Termination of propagation <termination>

Narrowing exact rationals around a cycle of relations can go on forever (`a = b / 2 + 1`, `b = a` narrows
towards 2 in ever smaller steps), so termination cannot rest on rounding. The rule:

+ `settle` splits the relation graph (fields as nodes, relations as edges) into strongly connected
  components and processes them in topological order. A field outside any cycle is narrowed once per
  incoming relation, exactly.
+ Inside a component, narrowing repeats until nothing changes (a fixpoint) or a hard step bound is reached.
  The bound is a fixed number of passes per component (a kernel constant per language version, the same on
  every platform), so the result is deterministic.
+ Every few passes the component is handed to the cycle solver, a part of `settle` and no external solver: it computes the
  fixpoint of linear relations exactly (policy iteration over rational linear systems) and encloses the others by linear
  bounds. A cycle that narrows without end is `field.empty`. A component that has not converged within the bound
  keeps the bounds reached so far (sound: narrowing only removes values that cannot occur), and the finding
  `settle.unconverged` (information) says that they may be wider than the fixpoint. Bounds are never rounded to
  make the iteration stop.
+ An empty set at any step is `field.empty` with the chain of statements that led to it.

Approximate bounds follow the same rule; their outward rounding is a property of float arithmetic, not a
termination device.

*Changes* @core "Numbers" (quantities were floats with outward rounding) and closes the "1/3 not
representable" limit of @datamodel. *Crates:* `zap-base` (from `zap-num`, `zap-units`). *Risk:* rational
growth in long chains; normalization after every operation and the overflow fallback bound it. Determinism is
easier, not harder: rational arithmetic is bit-identical everywhere.

== 7. Checks are rules in Zap <rulesinzap>

*Design.* A rule is a module of kind `check` whose body (code mode) queries the design and states findings.
The query language extends `nets where`; the full ERC rule `erc.range`, before (Rust) and after, is in
@nextsamples:

```zap
check SupplyRange for electrical {
  for n in nets where has(n.provided.voltage) and has(n.required.voltage) {
    if not (n.provided.voltage in n.required.voltage) {
      finding(error, "erc.range", at: n, message: tr("erc.range", net: n),
              labels: [(n.provider, "provides {n.provided.voltage}"), (n.consumer, "requires {n.required.voltage}")])
    }
  }
}

check Clearance(target: FabProfile = JlcpcbStandard2L) for layout {
  for (a, b) in copper_pairs(within: 1mm) where a.net != b.net {
    if distance(a.shape, b.shape) < clearance_of(target, a, b) { finding(error, "drc.clearance", at: [a.net, b.net]) }
  }
}
```

- Queries (values, @meaningsem): `nets where ..`, `T where ..`, `instances where ..`, `pins of x where ..`, `pairs(q1, q2)`, `copper of n`,
  `copper_pairs(within: d)`, facts by type (`purposes`, `affinities`). Every query is a query of the core, so a
  rule re-runs only on the scopes whose inputs changed.
- ERC, meaning obligations, purposes, affinities, fab limits and DRC become std `check` modules plus data (fab
  profiles as Zap data in `std::fab`, no longer `zap_layers::fab` in Rust). Rust provides only the fast
  geometry predicates behind the queries (spatial index, polygon distance, clearance per layer pair).
- `waive`, lint levels and finding codes work as today; a company adds rules as Zap modules.

*Replaces* the hand-written checks in `zap-check` and most of `zap-drc`. *Crates:* `zap-rules` (engine,
predicates), std. *Risk:* DRC speed (today 57 to 70 ms on the sensor node); the inner loops stay in Rust
predicates, rules only select and report, and `zap-bench` gates the port.

== 8. Fewer, coarser crates <crates2>

*Design.* The about fifty crates of 0.3 are fourteen library crates along real boundaries, plus the applications (text here
that describes 0.3 still uses the former names). Board and schematic *data* (fragments, facts, facet data) live
in `zap-model` and `zap-geom`; only drawing stays in `zap-scene`, so writers, rules and the view never need the
build, and the client never needs the compiler:

#table(
  columns: (auto, 1fr, 1fr),
  [Crate], [From], [May depend on],
  [`zap-base`], [`zap-num`, `zap-units`, `zap-diag`, `zap-world` (ports `World`, `Vcs`)], [(none)],
  [`zap-syntax`], [`zap-syntax`], [base],
  [`zap-model`], [`zap-field`, `zap-model`, `zap-resolve`; fragments, facts, facet data (board, schematic, body)
    that need no geometry, from `zap-board` and `zap-sch`], [base],
  [`zap-geom`], [`zap-sketch`, `zap-solve`, `zap-poly`, `zap-layers`, `zap-footprint`, zone fill, the laid-out board and schematic (data with shapes)], [base,
    model],
  [`zap-lang`], [`zap-types`, `zap-eval`, `zap-lint`, `zap-incr`, `zap-project`, `zap-sdk`, `zap-check` (elaboration runs it, so above it would close a cycle)], [base, syntax,
    model, geom],
  [`zap-rules`], [DRC engine and geometry predicates from `zap-drc`], [base, model, geom, lang],
  [`zap-solvers`], [`zap-route`, placement, schematic arrangement, `zap-parts`, `zap-supply`, the solver
    contract], [base, model, geom, lang],
  [`zap-io`], [`zap-io-gerber`, `zap-io-kicad`, `zap-io-step`, DXF, SVG, raster (one feature per format)], [base,
    model, geom],
  [`zap-build`], [`zap-target`; the build graph, the registries, lock, designators], [all above],
  [`zap-scene`], [`zap-scene`, `zap-render`, drawing of schematic and board from facet data], [base, model,
    geom],
  [`zap-protocol`], [`zap-protocol`: wire types only, the `Participant` type (@participants)], [base, scene],
  [`zap-session`], [`zap-ops`, `zap-editor`: transactions, tree merge, journal (@transactions)], [all above
    except client, ui],
  [`zap-client`], [`zap-client`], [base, syntax (writes layout statements for previews), scene, protocol],
  [`zap-ui`], [`zap-theme`, `zap-kit`, `zap-ui` (gallery as an example binary)], [base, syntax, scene,
    protocol, client],
)

`zap-scene` draws facet data and never sees the build. The web bundle is `zap-ui`, `zap-client`, `zap-scene`,
`zap-protocol`, `zap-syntax`, `zap-base` and the design data `zap-model` and `zap-geom` under the scene; it contains no
compiler, which `tools/check_layers.py` checks along every path of dependencies. Applications: `zap` (CLI, language
server, editor server, HTTP and MCP; goldens and benches as its tests and benches), `zap-desktop`, `zap-web`,
`zap-control`. Adapter libraries, linked only by applications: `zap-fs` (the file system
`World`, `Vcs` on `gix`, watching), `zap-wasm` (`CodeHost`, @wasmabi), `zap-typst`. `zap-test` stays a
dev-dependency. The layer rule of `AGENTS.md` keeps its form with this shorter table ; every
library crate builds for `wasm32`, and file watching, Git, network and processes live in the applications and
adapter libraries.

*Why:* compile units of this size still build in parallel, while crossing a boundary no longer needs a new
crate edge; the review's code-health list found most cross-crate churn at
boundaries that were not real.
