#import "lib.typ": *

= Prior art and conclusions <prior>

Research as of 14 December 2026. Sources at the end of the chapter. Statements without a source are our own
assessment.

== Overview

#table(
  columns: (auto, 1fr, 1fr),
  [Tool], [What it does well], [Where it falls short for us],
  [KiCad], [Open text formats (S-expressions), large feature set, many importers, variants since version 10.],
    [Global net names, libraries without parametrics, layout as a list of coordinates. The IPC API needed a
     running GUI up to version 10; headless arrived only with version 11.],
  [Altium Designer], [The feature benchmark: Constraint Manager, multi-board, harnesses, rigid-flex, 3D, output
    jobs.], [Binary containers (OLE/CFB), Windows, cloud lock-in via Altium 365, reuse only through copies and
    snippets.],
  [atopile], [Declarative language with modules, interfaces, units, tolerances, assertions; a solver picks parts.],
    [Compiler in Python, layout happens in KiCad. No shared model for circuit and geometry.],
  [tscircuit], [Circuits as React components in TypeScript, flat exchange format Circuit JSON, MIT-licensed
    autorouter.], [Needs a JavaScript runtime, no constraints on values, no professional layout.],
  [Diode Zener (`pcb`)], [A circuit language built on Starlark with components, nets, interfaces and physical
    quantities; toolchain in Rust on Meta's `starlark` crate; aimed at agents.], [Schematic only: layout is
    generated as KiCad files. Dynamically typed. No editor, no shared model for geometry.],
  [JITX], [Code generates circuit and layout, pin assignment via "provide/require", parametric land patterns.],
    [Proprietary, no free file format, no browser editor.],
  [Horizon EDA], [Clean part model: unit, entity, part, package, padstack kept separate; parametric padstacks.],
    [Parts by UUID instead of by language, no parametrics beyond padstacks.],
  [AllSpice], [Git host for hardware: visual diffs for schematic, layout and BOM; review as pull request.],
    [Works on foreign formats and has to interpret them after the fact.],
)

== What we adopt

- *From atopile:* values with unit and tolerance as intervals; assertions; part selection from constraints;
  interfaces as the connection contract.
- *From JITX:* pin assignment as a solvable problem (an MCU provides, a peripheral requires); footprints as
  functions; layout in code next to interactive layout.
- *From Horizon:* separating the logical unit (pins, gates), the package (pads) and the orderable part (MPN).
- *From tscircuit:* a flat, simple intermediate format for tooling; the viewer as an embeddable module.
- *From KiCad:* a text format people can read; one object per block; rules as expressions with conditions.
- *From Altium:* the feature list in @gap and the idea of maintaining rules in tables per net class.
- *From AllSpice:* the review flow, diff filters (only moved parts, only changed values), comments on objects.

== Typst as a model

Typst is not an EDA tool, but it has solved several of our problems for documents, in Rust, and is the closest
model for how ZapDesigner should feel. (From working knowledge of Typst, not re-verified for this document.)

#table(
  columns: (auto, 1fr, 1fr),
  [Level], [What Typst does], [What we take],
  [Language], [One file mixes two modes: markup for the common case and a real scripting language for
    everything else, with a cheap switch between them. Content is a first-class value that functions take,
    transform and return.], [The same split: a declarative design mode for the common case and a small code
    mode in the same file, with a visible switch (@codemode). A *design fragment* (circuit plus geometry) is a first-class
    value that functions can take and return (@fragments).],
  [Defaults and styling], [`set` rules give scoped defaults to elements; `show` rules transform all elements
    that match a selector.], [`set` rules for scoped design defaults; `show` rules as a candidate for rule-like
    transformations (@fragments).],
  [Purity], [Functions are pure; that is what makes caching sound.], [Same rule, same reason.],
  [Incremental compiler], [Memoization with tracked dependencies (the `comemo` crate) and an incremental
    parser, so recompiling after a keystroke takes milliseconds.], [The query architecture in @architecture;
    `comemo` is a candidate next to `salsa`.],
  [Environment abstraction], [The compiler sees files, packages and fonts only through one `World` trait. The
    same compiler therefore runs in a CLI, a language server and in the browser as WebAssembly.], [`zap-vfs`
    plays this role; it is the reason one core can serve browser, desktop and server.],
  [Convergence], [Layout may depend on itself (page numbers, references); the compiler iterates a bounded number
    of times and warns if it does not settle.], [Resolution has the same shape (pin choice depends on layout
    depends on pin choice): bounded iteration, a warning when it does not converge.],
  [Plugins], [WebAssembly modules called as pure functions.], [Code components (@levels).],
  [Packages], [Imported by namespace, name and version directly in the source; fetched and cached on demand.],
    [`pkg("ns/name")` with versions pinned in `zap.toml` and `zap.lock`.],
  [Live preview], [A watching compiler plus a preview that updates on every change and jumps between source and
    output in both directions.], [The editor server with live view (@editorserver); clicking an object jumps to
    its source line and back.],
  [Diagnostics], [Errors point at exact source spans, with hints.], [Same, extended by instance paths and
    derivation chains (@verification).],
)

#decision[Typst as the document engine][Beyond inspiration, Typst is used as a library: all document outputs
(schematic PDF with title blocks, fabrication and assembly drawings, harness drawings, BOM and check reports,
release notes) are Typst templates that receive design data and rendered views. It is Rust, compiles to
WebAssembly, and gives users a real language for their company templates instead of a proprietary template
editor. The other direction comes almost free: a Typst package that embeds a live view of a Zap design in a
document. The embedding API and license compatibility are unverified.]
== Deep dives: what we take in addition <deepdives>

From the sources of Typst 0.15.1 (with `comemo`) and of atopile (the last public commit of March 2026 and release 0.15.9). The conclusions, as far
as they change or sharpen this concept:

#table(
  columns: (auto, 1fr, 1fr),
  [From], [Finding], [Consequence here],
  [Typst], [Tests are many small cases per file with the expected diagnostics written inline, compared
    against text and hashed references per pipeline stage.], [The test harness is built this way from the
    first compiler commit; exact text references fit our deterministic output.],
  [Typst], [Syntax nodes carry numbered spans with gaps, so spans stay stable under edits; Typst itself
    scaled back fine-grained incremental reparsing as too error-prone for its gain.], [Stable spans as cache
    keys and for diagnostics; reuse of unchanged subtrees at declaration level only. Spans are not identity:
    paths and statement keys (@stmtkeys) stay separate.],
  [Typst], [Convergence records observations (question and hash of the answer), allows at most five
    iterations, delays errors to the last round, and each observation can explain why it did not settle.],
    [Exactly the mechanism for `resolved` parameters and rebuild rounds (@phases): bounded, with an
    explanation instead of "did not converge".],
  [Typst], [Diagnostics: several errors per run, hints with their own spans, trace points through calls,
    deduplication, replay on cache hits.], [Adopted, plus what we need on top: error codes, machine-applicable
    fixes, instance paths and derivations.],
  [Typst], [One declaration per element feeds constructor, `set` rule, documentation and completion; a
    per-field combine function says how values from several `set` rules merge. User-defined elements do not
    exist, which Typst is still working around.], [One field declaration feeds language, property panel, docs
    and completion, for kernel and user components alike from the start. The combine function is our
    narrowing.],
  [Typst], [Styles are a chain of entries, each with its source span. A `set` with a selector (show-set)
    changes fields of matching elements without creating objects.], [`set` rules implemented as such a chain:
    origin tracking and write-back targets fall out. Selector-scoped `set` is taken now; transforming `show`
    rules stay postponed.],
  [Typst], [`context` is the single, visible construct for reading what is only known later.], [The same
    role as our phase marker: reading a later phase is always written out, never implicit.],
  [Typst], [The environment (`World`) includes time and resources as tracked inputs.], [Confirms `zap-vfs` and
    the pure-input rule; the date used for sourcing snapshots is an input like a file.],
  [Typst], [Regrets: breaking changes without editions, no lock file, string paths, convergence that could
    not be debugged.], [All four are addressed in @core; keep it that way.],
  [Typst], [`comemo` is small and matches the observation-based convergence loop; `salsa` is stronger for
    IDE-style queries.], [The earlier choice of `salsa` is reopened: one phase is prototyped on each before
    deciding.],
  [atopile], [Its first solver was a general symbolic rewriter and hit iteration caps reported as solver
    bugs; the current default is one-shot interval propagation with named failure reasons.], [Supports our
    closed set of relations, bounded phases and "could not decide" findings. No general algebra system.],
  [atopile], [A requirement (the value must lie within) and a capability (the part accepts at least) are
    different relations.], [This is provided versus required (@provreq); it is checked as subset against
    superset, and stated in the kernel, not left to libraries.],
  [atopile], [Symbol identity matters (`x - x` is zero, not a widened interval); it uses float tolerances
    instead of outward rounding.], [The propagator tracks identity of terms; outward rounding as fixed in
    @core.],
  [atopile], [Part picking takes the first candidate from a hosted, closed backend, quantity one, no
    alternates, no lock file. When the service was withdrawn in 2026, builds broke for weeks.], [Builds never
    depend on a hosted service: dated, checksummed snapshots and the lock file (@parts). Selection as an
    explicit optimization is a real difference, not a refinement.],
  [atopile], [An implicit single-reference rule connected grounds across an isolation barrier.], [Confirms
    "no implicit connections"; a missing reference is a finding with a proposed fix.],
  [atopile], [Layout round-trips through KiCad files, with a long list of resulting defects.], [Confirms
    layout inside the model with exact integers; KiCad only at the border.],
  [atopile], [The company moved to a closed, hosted, agent-first editor; the public repository is declared
    stale.], [The open, offline, local-first position is free. An importer for the published language stays
    possible and low priority.],
  [atopile], [Useful outputs and surfaces: build step graph, variable report, power tree, task-shaped MCP
    tools, agent instructions kept in the repository.], [Taken as output and API ideas (@sessions).],
)

Statements about closed-source versions of atopile and about the Typst web app come from public posts and are
marked unverified in the research files.
== What nobody has

+ *One model for circuit and geometry.* Everywhere the layout is a second file that trails the circuit through a
  sync step. Here both are outputs of the same component.
+ *Real scopes for nets.* All classic tools connect by name. That is the root of a whole class of errors
  (accidentally identical net names, forgotten power ports).
+ *Parametric layout with a constraint solver.* Mechanical CAD has had this for decades, EDA has not.
+ *A live session with an agent.* Today's AI integrations write files and reload. Nobody shows the agent as a
  participant in the running edit.

== Building blocks that already exist

#table(
  columns: (auto, 1fr, auto),
  [Need], [Candidates], [Mind the license],
  [2D geometric constraints], [planegcs (FreeCAD, runs as WebAssembly), the SolveSpace solver, several pure Rust
    solvers with a WASM target], [SolveSpace is GPL],
  [Real-time sync], [Loro (Rust, movable tree), Automerge (Rust core), Yjs (most widely used); studied and not used: sync is a three-way merge on the syntax tree (@mergemodel)], [all permissive],
  [Reading Altium], [The format is well described by KiCad's developer docs and free parsers], [the existing Rust
    parser is GPL-3.0],
  [Manufacturing data], [Gerber X2/X3 and Excellon as the safe standard, IPC-2581 (open, XML), ODB++ (Siemens)], [],
  [Autorouting], [tscircuit autorouter (MIT), Freerouting via Specctra DSN], [],
)

#risk[License trap][Pulling in GPL code (SolveSpace solver, existing Altium parsers, KiCad source) fixes the
license of the whole core. Our own license must be decided before the first dependency (@roadmap).]

== Sources

- atopile: #link("https://github.com/atopile/atopile"), #link("https://atopile.io/"),
  #link("https://deepwiki.com/atopile/atopile")
- KiCad IPC API: #link("https://dev-docs.kicad.org/en/apis-and-binding/ipc-api/for-addon-developers/index.html")
- KiCad 10: #link("https://electwork.net/en/posts/kicad-10-new-features/"),
  #link("https://forum.kicad.info/t/post-v10-new-features-and-development-news/66611")
- Altium file format: #link("https://dev-docs.kicad.org/en/import-formats/altium/index.html"),
  #link("https://github.com/vadmium/python-altium/blob/master/format.md"), #link("https://lib.rs/crates/altium-format")
- Altium features: #link("https://www.altium.com/documentation/altium-designer/new"),
  #link("https://www.altium.com/documentation/altium-designer/harness-design")
- tscircuit: #link("https://github.com/tscircuit/tscircuit"), #link("https://www.npmjs.com/package/circuit-json"),
  #link("https://github.com/tscircuit/tscircuit-autorouter")
- Zener: #link("https://github.com/diodeinc/pcb"), #link("https://docs.pcb.new/pages/spec")
- Embeddable languages: #link("https://github.com/meta/starlark-rust"),
  #link("https://github.com/nickel-lang/nickel"), #link("https://github.com/kcl-lang/kcl"),
  #link("https://cuelang.org/docs/concept/the-logic-of-cue/")
- ngspice in the browser: #link("https://github.com/eelab-dev/EEcircuit"),
  #link("https://github.com/TheCleaners/ngspice-wasm")
- JITX: #link("https://docs.jitx.com/en/latest/essentials/design/index.html"), #link("https://www.jitx.com/")
- Horizon EDA: #link("https://docs.horizon-eda.org/en/latest/pool-elements.html"),
  #link("https://docs.horizon-eda.org/en/latest/why-another-eda-package.html")
- AllSpice: #link("https://allspice.io/post/why-use-git-for-hardware-pros-cons"),
  #link("https://learn.allspice.io/docs/design-reviews-101")
- Solvers: #link("https://github.com/Salusoft89/planegcs"), #link("https://github.com/mlightcad/awesome-cad")
- CRDT: #link("https://www.pkgpulse.com/guides/yjs-vs-automerge-vs-loro-crdt-libraries-2026"),
  #link("https://hld.handbook.academy/curriculum/architecture-patterns/crdt-applications/")
- Manufacturing formats: #link("https://pcbsync.com/pcb-file-formats-guide/"),
  #link("https://www.pcbcart.com/article/content/gerber-odb-ipc2581-choice.html")
- GPUI: #link("https://appdevelopermagazine.com/Rust-UI-Framework-GPUI-Goes-Standalone/"),
  #link("https://blog.openreplay.com/desktop-apps-rust-gpui-kit/")
- Bevy: #link("https://bevy.org/news/bevy-0-19/"), #link("https://github.com/bevyengine/bevy/blob/main/examples/README.md")
