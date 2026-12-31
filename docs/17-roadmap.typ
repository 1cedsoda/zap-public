#import "lib.typ": *

= Roadmap and decisions <roadmap>

== Where it stands

Built and used on the examples: the language with its standard library, the compiler, selection of parts, placement, routing,
rules, the editor in the browser and on the desktop, sessions of several people and agents, import from KiCad and Altium, and
the files for a fab. @gap says per feature what is there. Twelve boards from different fields go from source to fab files in the
gate (`tools/twelve_boards.py`).

*Datasheets.* `zap datasheet check` and the extraction (`zs-extract`) read a page alike. On 143 modules made from datasheets, 345 values
are quoted with page and words: the check refuses 50 of them and asks to look at 60; before it refused 153. With every value made wrong by
a factor of 1.3 it refuses 344 of 345, and the one it passes is by chance the value of the neighbouring condition. What it refuses is not
an error rate: the 48 values that can be compared with labels made by hand are too few for one.

*Packages.* std draws 311 of the 328 outlines that the parts side knows, and `zs-gen` has no land patterns of its own any more. The 17
others are no-lead packages whose pins do not follow from their dimensions; their pads are written out.

*Parts.* `zs sync kicad --catalogue` takes about 12 000 parts of 135 makers from KiCad's library, each with its symbol, its package and
the maker's datasheet as source. No distributor is asked for them. Of 150 of these parts, drawn at random, 97 datasheets could be fetched;
89 parts got limits from them and 42 a table of pins.

*Parts that boards use.* In the schematics of 617 open KiCad projects on GitHub, 137 parts of that catalogue stand by their exact number in
three projects or more. For 96 of them the datasheet could be fetched; most of the other links are refused or lead to something else. 78 got
limits with page and words, 50 of these for the supply; the rest are diodes and transistors. An agent, no person, read the voltages and
currents against their quotation. That found nine wrong ones, which are right now or left out: the range that an INA226 and an ADS1115 measure taken for
their supply, a dash of a range taken for a minus, twice a maximum that holds for 400 ms, and four times the column or row of another part
of the family. Two known ones still err to the safe side: LM358 has the 26 V of the part beside it instead of 32 V, and 2N7000 its current at
100 °C. An operating range beyond the maximum is refused. Where a part has several supply pins, a limit is stated for those that
the datasheet names beside it; of the others the design is told that nothing is known.

*Agents.* Of the twenty tasks of `tools/agent_measure`, three runs each, Codex with its usual model solves 60 of 60: 44 s and
195 000 tokens of input for a task on average, nine tenths of them cached. The small `gpt-6-luna`, three runs each, solves 37 of 60; with a
guide that says that proposing is all that is asked for 38; and with `board.route_auto` taking a width and a clearance, and an overlap
telling where there is room, 39. That is no more than chance: none of the repairs has been shown to help it. In the last measurement 11 of
the 60 runs ended without a proposal, and none of the three that were to design a board from nothing began. No agent was told of a free
place in it, so what that hint is worth is not known. Claude Code was not measured.

*Not proven yet:* no board made with it has been manufactured, and no distributor has been asked with a real key.

== What comes next

The order is the statement; there are no dates.

#table(
  columns: (auto, 1fr, 1fr),
  [Step], [Content], [Proof],
  [1 Real offers], [DigiKey, Mouser, element14, Nexar and JLCPCB's official interface with real keys. A search for parts that JLCPCB
    can assemble: its interface answers for known numbers only.], [`zap supply fetch` prices the sensor node from each.],
  [2 A manufactured board], [The sensor node ordered, assembled and measured.], [It works, and what did not is a case in the corpus.],
  [3 Limits for the many], [Of the 137 parts that open projects use most, 59 have no limits yet: for 41 the datasheet could not be
    fetched, which a distributor with a key may have, and from 18 datasheets none were read.], [Limits with page and words for
    nine of ten.],
  [4 Another agent measured], [Claude Code on the twenty tasks of `tools/agent_measure`.], [Success, time and tokens
    per task; the most frequent causes of failure repaired.],
)

Later, when somebody needs it: ODB++ (its licence comes with a programme of Siemens), signal integrity beyond closed
forms, a hub for review and registry (@hub), scales above the board (@domains).

== Risks

#table(
  columns: (1fr, 1.3fr),
  [Risk], [Countermeasure],
  [Scope: Altium parity is an undertaking of many years.], [Levels A/B/C; serve one segment completely early
    (medium boards, teams with a software culture) instead of everything halfway.],
  [Write-back into source feels unnatural in edge cases (arrays, computed values).], [Prototype early; a clear
    rule "change the rule or add an exception"; adapt the language if needed.],
  [A new language puts off electronics engineers.], [The UI must be fully usable without typing; text is an
    offer, not an obligation. Import makes the entry.],
  [Layout as text gets large and slow (tens of thousands of lines).], [Incremental parser, splitting into files
    per block; measure from phase 1.],
  [Parametrics and hand-drawn tracks get along badly.], [Staged plan in @layout; parametrics initially promise
    only placement, footprints, outlines.],
  [WebAssembly limits: memory, threads, Git, file access.], [Storage abstraction; large boards as the yardstick
    from phase 1; native core on the desktop.],
  [Solver not deterministic across platforms.], [Own math, grid, toolchain pinning, comparison tests browser
    against native in CI.],
  [An all-Rust UI: young toolkits, weaker accessibility and text input in the browser.], [Own renderer
    independent of the toolkit; toolkit chosen in the vertical slice (@ui).],
  [Scope creep in Zap: every missing feature looks like a small language addition.], [The fence in @codemode;
    beyond it, Rust.],
  [The resolver: incomplete propagation or exploding search.], [Restricted relations, finite domains, step
    budget, lock file (@resolver); prototype in phase 0.],
  [License mixing through GPL dependencies.], [Decide the license first; dependency check in CI.],
  [Breadth: scales above the board each bring their own standards and catalogs.], [Order in @domains: a scale
    starts only when the one below is at level B; tiny device and cabinet designs in the core's tests from day
    one.],
  [Competition: atopile is moving in the same direction (browser view, Altium import).], [Differentiate through
    layout in the same model, live session and a professional editor; get to the vertical slice quickly.],
)

== Decisions <decided>

The one decision register of the project. Every decision has one ID; other chapters cite it by ID and link to
the chapter that states it. N is unused; the earlier letters D, F, G and H of this chapter became G, B, V and AD.

#[
#set text(size: 9.5pt)
#table(
  columns: (auto, auto, 1fr),
  [ID], [Topic], [Decision],
  table.cell(colspan: 3)[*Product, license, process*],
  [BA], [Scope], [The architecture stays general across scales; the first product is PCB design for small
    hardware teams with a software culture and agent use.],
  [BB], [License], [Two licences, as in the box below.],
  [A], [Compatibility], [None before 1.0; editions as in Rust from 1.0; for packages, narrowing what is accepted is then a
    breaking change (@next10).],
  table.cell(colspan: 3)[*Language*],
  [BC], [Language], [Zap with design mode and a fenced code mode, after Typst; Rust for compiled code.],
  [AM], [Visibility], [Everything public until 1.0, no `pub`; packages export their whole namespace;
    revisited at 1.0.],
  [C], [Connections], [`connect a, b, ..`, net bodies and port blocks replace `~`.],
  [D], [Rest marker], [`_: nc` in port blocks.],
  [E], [Module kinds], [`module` for blocks, `component` only for physical parts; `package`, `symbol`, `board`,
    `panel`, `context`, `check`, `test`, `translations`, `quote` as kinds (@nextkinds).],
  [F], [Module shape], [Parameters in the module header; body sections by formatter convention.],
  [G], [Keywords], [`default` (for Typst's `set`), `transform` (for `show`), `title` for multilingual labels;
    `default`, `override`, `transform`, refinement and context `extends` are one patch concept (selector plus
    operation) in one fixed order (@nextrules).],
  [V], [Small grammar], [Kernel keywords and `moved` are statements; everything else is a std call returning
    facts; `assert` only checks; no attributes (@smallgrammar).],
  [J], [Text], [`Text` (key, source, inline translations, built by `tr(..)` and `text(..)`) with translation
      modules in Zap; Fluent for UI chrome; UI in English and Simplified Chinese (@nexttext).],
    [AO], [Lambdas], [One lambda syntax, `(x) => expr`; the other forms are removed.],
  [X], [Numbers], [Exact rational bounds for literal-derived values, approximate intervals only for real
    arithmetic (@exactnumbers); `num-units` on the Rust side behind our own unit table.],
  [BD], [Net semantics], [Meanings (`meaning`, `is`, `can`, `exclusive`, `pairs`, derived threshold meanings)
    replace roles, tags and `provide`; specs and classes fold into meanings; pin assignment through
    `assign(part, Interface)` (@meanings, @meaningsem).],
  [BE], [Identity], [Paths, with `moved old -> new` written by the tools on rename.],
  [S], [Patterns], [Lattice-keyed collections declared with a pattern's keys (`{keys(p): T}`) and placed by
      `place(x, at: p)` under the one broadcasting rule for port blocks, `connect`, fact calls and patterns
      (@broadcast; no `over`); instance patterns clip only by phase-1 areas.],
  table.cell(colspan: 3)[*Core, solvers, geometry*],
  [T], [Query core], [`comemo` with fragments per instance (@querycore).],
  [U], [Build graph], [One build graph; every front end is a client (@buildgraph).],
  [AA], [Crates], [Fourteen library crates plus applications; the web client links no compiler (@crates2).],
  [AB], [Kernel], [Medium-neutral, electrical as `std::electrical`.],
  [BF], [Core engines], [Own small resolver (propagation, then bounded search) and own geometry solver.],
  [W], [Geometry], [Geometry as values; footprints, symbols and bodies as std Zap, Rust generators deleted after
    golden equality; WebAssembly as escape hatch (@geomvalue).],
  [Y], [Rules], [Checks as `check` modules in Zap with design queries; Rust only for geometry predicates
    (@rulesinzap).],
  [Z], [Pinned results], [Only search and optimisation results are pinned (placement, routing, arrangement,
    selection, shove, panel layout, swap proposals), per subject and input hash; deterministic generators are
    derived queries; hand-routed tracks are source (@pinned).],
  [K], [Relations], [One relation vocabulary (@relations: `near`, `apart`, `compact`, `loop`, `align`, ..) for sketch,
    placement, routing, schematic and 3D; obligations are met only by declared purposes, which imply affinities
    as soft objectives that never override constraints (@nextaffinity, @purpose).],
  [AK], [Shove], [A shove of automatically routed copper writes its result back as hand points; track nodes have
    stable ids (@proroute).],
  [AL], [Route preview], [Live routing preview through a protocol query, not through source edits (@proroute).],
  [BG], [Layout], [Constructed, not moved (@construct); routing stages 1 and 2 in the product, topological
    routing as research.],
  [B], [Sheet symbols], [Concave notch toward the parent, convex port tab inside the module; interlocking when
    expanded (@nextsheet).],
  [AE], [Schematic pages], [The schematic is an infinite canvas per module; pages, frames, title blocks and page
    cross-references belong to `zap-doc` documents (@proschem).],
  [BH], [3D], [Generated mesh bodies, visual state and interaction; STEP export by our own writer
    (`zap-io-step`); no B-rep kernel in the core.],
  [AG], [STEP import], [OpenCascade in a separate process behind a `CadKernel` port (@promech).],
  [AC], [Simulation], [A test facet behind a simulator port; ngspice out of process; operating point (rung 1)
    in the core.],
  table.cell(colspan: 3)[*Production and parts*],
  [H], [Contexts], [The one place of variability: a context chooses the root, marks parts fitted or not fitted
    and sets production settings; contexts are values of the std struct `Context` with struct-update
        inheritance; builds and variants are contexts, campaigns are a separate std value `campaign([..])`
        (@contextsem).],
  [I], [Designators], [Per context, role (print, assembly) and scope; defaults print per board in path order,
    assembly same as print.],
  [BI], [Fab target], [The target is a context setting and the profiles are Zap data in `std::fab`.],
  [BJ], [Part selection], [A dated supply snapshot and `zap.lock`; selection behind a solver port with a
    deterministic greedy default verified by re-elaboration; changes classified (sourcing, drop-in, compatible,
    breaking). Selection is a pinned result (reuse, least change, `--fresh`, `frozen`); `frozen`
    replaces the opt-in lock.],
  [Q], [Quotes], [Behind a provider port, run in the explicit run class, always for a quantity, as ranges;
    provider pricing as `quote` modules.],
  [BK], [Libraries], [Two stacks, definitions and offers; three lifecycle ladders (design maturity, library
    verification, market status); KiCad library import plus a small curated set, distributor data later.],
  [BL], [Production], [Requirements with must, prefer and origin; production stages (fab, assembly, hand);
    change classes per build (@production, @nextprod).],
  table.cell(colspan: 3)[*Architecture, sessions, hosting*],
  [BM], [Structure], [Ports and adapters (@ports); renderer, toolkit, solvers, simulator and formats are
    replaceable.],
  [BN], [UI toolkit], [GPUI for web and desktop with the same views; `zap-render` draws through a device hook in
    GPUI (fork `1cedsoda/gpui`, branch `zap-wgpu-hook`, pinned, offered upstream); macOS and Windows need the
    hook in Metal and D3D or GPUI's `wgpu` renderer there.],
  [BO], [Session layer], [A `session` layer (`zap-protocol`, `zap-editor`, `zap-client`) between views and
    applications; editor client on web and desktop, editor server bundled in the desktop program or run hosted
    or via `zap edit`.],
  [L], [Merge], [Write-through to disk; three-way merge on the syntax tree (no CRDT); the change committed first
    wins; agents work as proposals; the disk is a participant like any other; `zap diff` and `zap merge` as Git
    drivers (@mergemodel, @gitmerge).],
  [BP], [Participants], [Humans, agents, disk and CLI are participants of one model; each agent has its own Git
    worktree and a scoped token; one transaction journal, undo per participant (@participants,
        @transactions).],
  [R], [Workbench], [Left and right docks only, no bottom dock.],
  [O], [Typst], [Export data set and `zap-doc` package first, embedded `zap-typst` second, no Typst plugin.],
  [P], [WebAssembly], [Precompiled modules on `wasmtime` with exact fuel, in server, desktop and CI only (no
      browser adapter); the ABI imports only the versioned `zap_abi` functions (@wasmabi); trust per project,
      granted only by humans (@wasmtrust); WIT later.],
  [M], [Hosting], [Own sandboxes: e2b-minimal plus a Rust `zap-control` and gateway on `e2b-rs`, a
    `LocalProcess` backend without KVM, one compose file (@nexte2b).],
  [BQ], [Hub], [Postponed; local folders and Git.],
  [BR], [Verification], [Missing specs are hints by default, errors by project setting; coverage report always
    on.],
)
]

#decision[License: open language, source-available program][
- *Apache-2.0:* what one needs to read, write and generate `.zap` files and to build tools around them: the specification with
  the standard library and the corpus, the examples, the document package, the documentation, the grammar for other editors, the
  number and unit types and the SDK for WebAssembly modules.
- *Functional Source License (FSL-1.1-ALv2):* everything else. Free to use, change and pass on for any purpose but a competing
  product; every version becomes Apache-2.0 two years after it was made available.
`LICENSE.md` names the paths. What a design contains of std is Apache-2.0, so designs are free. No GPL or AGPL code is linked;
copyleft engines (ngspice, Open CASCADE) run as separate processes behind a port.]
