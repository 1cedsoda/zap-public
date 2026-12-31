#import "lib.typ": *

= Architecture <architecture>

== Layers

There is one compilation, and every front end is a client of it (@buildgraph):

```
 zap check / export / doc / quote  ─┐
 editor server (UI, live view)      ├──▶  Build { world, context }  ──▶  queries: design, nets, findings,
 language server, MCP, HTTP API     │       (incremental query core,      scenes, gerbers, bom, cpl, docs
 tests, benches, goldens           ─┘        @querycore)                  data, quote, diff(rev_a, rev_b)
                                              │
                                   World adapters: file system with the `Vcs` port on gix;
                                   in-memory for tests
```

The editor server is the long-lived holder of build databases for a working tree; the CLI and the language
server attach to it when it runs and open their own database otherwise. Everything inside the build is Rust
without platform dependencies and compiles to `wasm32` and native; file watching, Git, network and processes
live in the applications (@crates2).

== Compiler stages

#table(
  columns: (auto, 1fr, 1fr),
  [Stage], [Job], [Result],
  [Parser], [Error-tolerant, lossless (whitespace and comments are kept).], [syntax tree per file],
  [Names and types], [Imports, scopes, units, interface compatibility.], [typed program],
  [Elaboration], [Substitute parameters, expand collections, evaluate code mode, run compiled modules, create instances.], [instance tree with paths],
  [Design graph], [Merge nets, collect constraints, bind rules.], [*Zap IR* (below)],
  [Resolution], [Narrow intervals, choose parts and pins, solve geometry. Reads pinned results from `zap.lock/`;
    only the lock owner writes it (@lockowner).], [fully determined design],
  [Realization], [Schematic geometry, copper, zone fill, 3D.], [drawable and exportable data],
  [Checking], [ERC, DRC, rules, assertions.], [findings with path and source],
  [Output], [Manufacturing data, BOM, foreign formats, images.], [files],
)

The stages are built as *queries with dependencies* (as in rust-analyzer): if a resistor value changes, only what
depends on it is recomputed. This is the precondition for compiling on every mouse move in the editor. Typst is the
model here (@prior); `comemo` is the library for it, chosen after prototyping both.
The stages map onto the phases of @phases, each with its own engine; they are the queries of @querycore.

== Zap IR: the neutral model

The IR is the design after elaboration: a tree of instances with parameters, a set of nets with their
connections, constraints, and geometry elements in local coordinate systems. It is

- the target of all importers and the source of all exporters (@interop),
- serializable as JSON and compact binary, with a versioned schema (@versions),
- what viewers, diff and checks read; a diff does not need to start the editor.

Repeated instances are kept as a reference to a definition plus a transform, never forcibly flattened (@domains).

== How the UI writes text

Every edit is an operation of a transaction (@transactions), e.g. "move `board.psu.c_out` to (12.5 mm, 3 mm)".
The operation is translated into the smallest possible text change: for every object the compiler knows the
source location and the statement key (@stmtkeys) that produced it.

#table(
  columns: (1fr, 1fr),
  [Case], [What is written],
  [The instance appears once in the source], [The instance's line, or its fact in the facet file, is changed.],
  [The instance comes from an array or a reused component], [The user chooses: change the rule (affects all), or add
    an exception at exactly this path (`override led[3]#place@r { at: .. }`).],
  [The value is computed], [The UI shows the formula; changing it offers "replace formula" or "change input".],
  [The object comes from a package], [Not editable; the UI offers overriding at the use site or deriving.],
)

Placement, tracks, zones and other presentation facts are written into the facet file of their module, everything
else into the module body (@querycore), so a logical diff does not drown in coordinates.

== A project on disk <files>

```
my-board/
  zap.toml              package metadata, dependencies, default context, settings (@zaptoml)
  zap.lock/             toolchain and std, packages, pinned solver results, designators (@lockowner)
  supply/2026-12-16.json  supply snapshot: offers per part number on that day (`zap supply fetch`)
  src/
    board.zap           circuit (logical), contexts
    board.sch.zap       schematic facet: symbol positions, wire routing
    board.pcb.zap       layout facet: placement, tracks, zones
    psu/regulator.zap
    psu/regulator.pcb.zap  reusable layout of this block
  lib/                  project-local parts, footprints, symbols
  rules/jlc-4layer.zap  fab rules as a module
  assets/               3D models (STEP), images, datasheets (Git LFS)
  out/                  build outputs, not committed
  .zap/                 ignored: agent worktrees; server state is outside (@security)
```

Rules for the files:

- All file kinds are the same language with the same grammar. A facet file (`x.sch.zap`, `x.pcb.zap`)
  contributes facts to the root module of `x.zap` and refers to it through paths (@querycore).
- *One object per line, sorted by path*, enforced by the formatter. Two people moving different parts never
  produce a text conflict.
- Coordinates are integer nanometers in the IR and decimal millimeters in text, always relative to the parent
  module.
- Solver results are pinned in `zap.lock/`, not in the source (@pinned). The source contains intent, including
  hand-routed tracks.
- Large binaries (3D models) live in the same repository via Git LFS.

Because files are sorted and line-oriented, Git's text merge is usually enough. For the rest, the tree merge
(@mergemodel) is Git's merge driver `zap merge`, set up by `zap init` (@gitmerge).

=== `zap.toml` <zaptoml>

`zap.toml` holds only what cannot be Zap, and this list is normative:

#table(
  columns: (auto, 1fr),
  [Section], [Content],
  [`[package]`], [`name`, `version`, `kind`, `zap` (the toolchain version the package is written for)],
  [`[dependencies]`], [Path and Git dependencies (@nextdeps)],
  [`default_context`], [The context a plain `zap build` uses (@nextctx); a key of its own, above the first table],
  [`[i18n]`], [Source language of the project's texts (@nexttext)],
  [`[limits]`], [Build limits: the steps of an evaluation, `wasm_fuel` and wasm memory, clamped by toolchain constants (@wasmabi)],
  [`[trust]`], [Hashes of trusted WebAssembly modules (@wasmtrust)],
  [`[supply]`], [`commit`: sources of offers whose snapshots may be committed although their terms restrict it],
  [`[lints]`], [Lint levels],
  [`[editor]`], [Editor preferences (renderers, @nextrenderers)],
)

Everything else (fabs, stackups, variants, production settings, designator scopes) is Zap, in contexts.

== Determinism

The same commit and context must produce the same bytes on every platform, otherwise diffs and lock files are
worthless. A build is a pure function of the commit plus the context; the context also carries the inputs that
would otherwise leak from the host (build date, limits, solver policy), and the trust set can only block a
build, never change it (@wasmtrust).

- No floating-point results in stored data: float solvers snap to the nanometer grid at the solver boundary
  (@pinned).
- No platform-dependent math (own `libm`), fixed iteration orders, no hash ordering in outputs.
- *The build date is an input:* the pure core reads no clock, the application states the day (UTC). For a build of
  the command line it is what `SOURCE_DATE_EPOCH` says, else the commit date of `HEAD` (from the `Vcs` port), else
  today. A session of the editor or the language server shows the working tree: it is of today and follows midnight,
  unless the variable states a day. Waivers and offers are compared with the date, or with the `date` of the context
  where it states one; `zap.json`, the Gerber job file and the STEP header state the day of the build.
- *std is a locked package:* `zap.lock/` records the toolchain version and std's content hash; another
  toolchain gives `toolchain.mismatch` (a warning in the editor, an error in `zap export`).
- *Solver upgrades:* a pinned result of an older solver version is reused while its input hash matches; `zap
  solve --upgrade` re-solves with least change and shows the diff.

=== Versions between processes and artefacts <versions>

`server.json` in the project's state (@security) carries `version` and `protocol`; a client of another protocol does not attach and compiles
cold with a note. The IR, `zap.json` of the Typst data set (@nexttypst) and the out-of-process engine messages
(@outofprocess) carry a `schema` version; readers refuse an unknown major. Ports state the contract version they
speak.

== Ports: replaceable parts <ports>

The system is built so that any part can be swapped, upgraded or rewritten without touching the others. The
core defines a *port* (a small trait plus plain data types), every implementation is an *adapter*, and nothing
depends on an adapter except the application that wires them together. This table is the one list of ports;
other chapters refer to its rows.

#table(
  columns: (auto, auto, auto, auto, 1fr),
  [Port], [Crate], [Boundary], [Result], [Adapters (first, later)],
  [`World`], [base], [in-proc], [pure], [file system (`zap-fs`), in-memory for tests],
  [`Disk`], [base], [in-proc], [pure input], [directories outside a world, to find a project and the ones it
    names: the file system (`zap-fs`), in-memory],
  [`Vcs`], [base], [in-proc], [pure input], [`gix` in `zap-fs` (status, file at a revision, `HEAD` date)],
  [`Scene`], [scene], [in-proc], [pure], [`wgpu` 2D/3D renderer, headless image, SVG/PDF, GPUI primitives],
  [`Solver` (@pinned)], [solvers], [in-proc, process], [pinned], [placement, router, schematic arrangement,
    geometry sketches, part selection, pin assignment, designators, panel nesting; external programs, AI],
  [`Resolver`], [lang], [in-proc], [pure], [own interval propagator],
  [`CadKernel`], [geom], [process], [cached], [Open CASCADE (`zap::cad`), recorded models for tests],
  [`Simulator`], [solvers], [process], [cached], [ngspice (`zap::sim`), recorded answers for tests; interval solver (in-proc, pure); event kernel],
  [`Format`], [io], [in-proc], [pure], [one feature of `zap-io` per format],
  [`CodeHost`], [lang], [in-proc], [pure], [`zap-wasm` on `wasmtime` (@wasmabi)],
  [`LibrarySource`], [solvers], [network], [snapshot], [local library, KiCad libraries, company libraries
    (@nextlibs)],
  [`SupplySource`], [solvers], [network], [snapshot], [snapshot file, JLCPCB search, distributor APIs, ERP],
  [`QuoteSource`], [solvers], [network], [snapshot], [fab and assembler quote adapters (@nextprod)],
  [`SessionBackend`], [`zap-control`], [process], [n/a], [`E2b`, `LocalProcess` (@nexte2b)],
  [UI shell], [ui], [in-proc], [n/a], [GPUI on web and desktop (@ui)],
)

_Result_: *pure* = recomputed and bit-reproducible; *pinned* = stored in the lock with engine name and version
and reused while the input hash matches (@pinned); *cached* = kept by input hash and engine version outside the
lock and computed again when missing (@outofprocess); *snapshot* = network data fetched on request into a dated file
that the build reads.

Rules that make this real:

- *Every engine is a port.* Solvers, simulators, kernels, renderers, storage, VCS, code hosts, session
  backends, quote, supply and library sources are ports from day one, each with a conformance suite and a fake
  adapter (the second use). Inside an engine, code stays direct. A `tools/` check verifies that every trait
  marked `#[port]` has a row here and a conformance test module.
- *Data at the boundary.* Ports exchange plain, serializable data defined in the core (IR, scene, operations),
  never types of a third-party library. The same data crosses process and network boundaries, which is why a
  thin client and a headless server fall out of the same design.
- *The design graph is the only meeting point.* Parts talk to each other through the design graph and its
  derived data, not directly.
- *Conformance tests per port.* Each port has a test suite that every adapter must pass, with golden results
  (with tolerances for pinned engines), so replacing an adapter is a measured change.
- *Versioned contracts* (@versions).

=== Out-of-process engines <outofprocess>

ngspice, OpenCascade, external solvers and AI share one adapter contract: versioned request and response over
stdio; engine name and version in every cache key and pinned result; a wall-clock timeout; no network unless
the port's boundary is `network` (library, supply, quotes); secrets only from the application's keychain or
the environment, never stored in a hosted sandbox's files. Results that are not bit-reproducible (SPICE,
OpenCascade tessellation, AI) are cached by input hash and engine version, not pinned (only search and
optimisation results are pinned, @solverrule); tests compare them with tolerances, and
they are excluded from `--determinism`. The simulator's contract is `zap_solvers::sim` (`Request`, `Response`, `schema` 1):
`zap simulate` speaks it on stdio, `POST /api/simulate` of the editor server over HTTP; results are kept in
`cache/sim` of the project's state (@security). The ngspice program is `ZAP_NGSPICE`, else `ngspice` on `PATH`. Vendor model text is reduced to
definitions first: ngspice executes shell commands and reads files that a netlist names. The contract of the
kernel is `zap_geom::cad` (`schema` 1: a line of JSON and the STEP file in, a `Model` out). `zap model` runs it;
models are kept in `cache/cad` there by the hash of the file. The program is `ZAP_OCCT`, else `zap-occt` on `PATH`
(`tools/occt.sh` gets one). In the browser these engines are reached through the editor server.

== Crates

The library crates and their dependency rule are @crates2 (fourteen libraries along real boundaries; the enforced table is in `AGENTS.md`). Around them:

#table(
  columns: (auto, 1fr),
  [Kind], [Crates],
  [Applications], [`zap` (CLI, language server, editor server, HTTP and MCP), `zap-desktop`, `zap-web` (the
    browser bundle: `zap-ui`, `zap-client`, `zap-scene`, `zap-protocol`, `zap-syntax`, `zap-geom`, `zap-model`, `zap-base`; no compiler),
    `zap-control` (hosted sessions and gateway, @nexte2b)],
  [Adapter libraries], [`zap-fs` (file system `World`, `Vcs` on `gix`, watching), `zap-wasm`
    (`CodeHost` on `wasmtime`, @wasmabi), `zap-typst` (embedded Typst, @nexttypst); linked only by applications],
  [Dev], [`zap-test` (dev-dependency), goldens and benches as tests and benches of `zap`],
)

== UI and platforms

#table(
  columns: (auto, 1fr, 1fr),
  [Target], [Structure], [Storage],
  [Browser], [Editor client only (`zap-web`): GPUI as WebAssembly, drawing via `wgpu` (WebGPU, fallback
    WebGL2), served by the editor server it talks to (`zap edit --web`, or a hosted session whose list comes
    from the gateway, @nexte2b).], [On the server's side; the client keeps no project files and has no Git],
  [Desktop], [Editor client and editor server in one native program (`zap-desktop`): the same GPUI views as
    the browser, the server in-process over the same protocol, no webview, no cloud needed.], [File system,
    Git through `gix`],
  [Headless], [The `zap` binary: `build`, `check`, `fmt`, `export`, `import`, `edit` (editor server with live
    view).], [File system],
)

== Everything in Rust <rust>

#decision[One language for everything][Compiler, solvers, checking, UI, server, CLI, language server and the
hosting service are Rust. There is no hand-written TypeScript or JavaScript. In the browser only the loader
generated by `wasm-bindgen` remains; browser APIs (WebSocket, clipboard, workers) are called from Rust through
`web-sys`.]

What it buys: the same code and the same types from the grammar to the mouse pointer, no serialization boundary
between core and UI, a desktop app without a webview, one build system, one test environment.

What it costs, and how we deal with it:

#table(
  columns: (1fr, 1.3fr),
  [Cost], [Handling],
  [No off-the-shelf code editor as is common on the web.], [Use the toolkit's editor component where one exists
    (below), otherwise an own building block on the lossless syntax tree; language features come straight from
    `zap-lang`, without the detour through the LSP protocol.],
  [Rust UIs mostly draw to a surface themselves instead of into the DOM: accessibility, text input (IME),
    clipboard and mobile are weaker in the browser.], [Test against these points early; choose the toolkit
    accordingly.],
  [Smaller supply of ready-made widgets, fewer developers on the market.], [A narrow own widget set; a
    professional tool needs its own anyway.],
  [Size of the WebAssembly module and load time.], [The web bundle contains no compiler (@crates2); its size is
    budgeted (@perfbudgets).],
  [Third-party building blocks in C/C++ (B-rep kernel, SPICE) do not fit the picture.], [Prefer Rust
    alternatives; where none exist, run them out of process behind a port (@outofprocess), never linked into
    the core.],
)

== Canvas: 2D and 3D from one scene <view>

As in Altium, the board view switches between 2D and 3D at any time. It is not a second program but the same scene
with a different camera:

- `zap-scene` builds *one* scene from the realized design: copper, mask, silkscreen and drills per layer with
  real height from the stackup, plus part bodies (generated from the footprint or a STEP model).
- *2D* is the orthographic top view with layer colors, transparency, single-layer mode and mirroring for the
  bottom side. *3D* is the same scene in perspective or orthographic with material and light.
- Switching by key (after Altium: `2` and `3`) with a camera move; selection and viewport are kept. Split view
  (2D next to 3D, schematic next to layout) with linked selection.
- Tools work on the scene, not on the view: selecting, measuring, moving and rotating parts, collision and height
  checks also work in 3D. Routing stays a 2D tool.
- Also: section view, exploded stackup, show enclosure, rigid-flex folded (level C).

#decision[Own renderer, independent of the UI toolkit][`zap-scene` draws directly through `wgpu` into a texture
or surface and knows nothing about widgets. The UI embeds that surface. The same renderer thus runs in the
editor, in the web client and headless (images for API, MCP and diff), and the choice of UI toolkit stays
exchangeable.]

Reason against an off-the-shelf 3D engine as the renderer: a board is the hard problem in 2D (millions of
primitives, exact layer blending, text at every zoom level) and an easy one in 3D (extruded shapes and part
bodies). That calls for a specialized 2D pipeline, not a general scene graph.

== UI toolkit <ui>

As of 14 December 2026 (researched, not tried hands-on):

#table(
  columns: (auto, 1fr, 1fr),
  [Candidate], [For], [Against],
  [GPUI (Zed)], [Built for a professional editor: text rendering, large lists, keyboard operation, docking. Since
    December 2026 its own repository under Apache-2.0 with a browser target via WebAssembly. A component
    collection with code editor, tables and dock layout exists.], [The browser target is days old. Whether an own
    `wgpu` surface can be embedded cleanly is unverified and the decisive question. The API still changes.],
  [Bevy], [A complete 3D renderer on `wgpu`, ECS suits scenes, runs in the browser.], [A game engine: the renderer
    solves the easy problem (3D) and not the hard one (2D). The widgets are young (text input only since 2026);
    no docking, no code editor, no large tables. Frequent breaking changes between versions, large WebAssembly
    module, WebGPU in the browser experimental according to its own docs.],
  [egui], [Productive immediately, proven in browser and native, embedding a `wgpu` surface is standard.],
    [Immediate mode: polish, complex layouts and a text editor take more effort; quickly looks like a tool rather
    than a product.],
  [Xilem/Vello, Slint, Makepad], [Individual strengths each.], [Not examined further.],
)

#decision[GPUI for web and desktop, Bevy not as the foundation][Decided on 15 December 2026 (replacing an
interim egui decision from the spike). GPUI has the stronger base for a professional
editor: text stack with IME on the web, accessibility on desktop, virtualised lists, dock, tables and a code
editor (gpui-component), and the same views build for native and WebAssembly. It already uses `wgpu` 31 like
`zap-scene`.

The spike's blocker is how `zap-scene` draws into a GPUI frame: GPUI keeps its `wgpu` device private on Linux
and the web, and a CPU readback per frame is too slow for panning a large board. The plan:
+ *Main path:* a small hook in GPUI that hands its device and queue to an embedder and draws a `wgpu` texture
  as an element (next to the existing macOS-only surface). Carried as a pinned fork, offered upstream. Then
  `zap-scene` draws into that texture on GPUI's device, as it did on egui's.
+ *Fallback for 2D:* a second scene adapter that paints the 2D scene with GPUI's own primitives (paths, quads,
  sprites). The scene port (@ports) already keeps the renderer replaceable; 3D needs the main path.
The first slice proves the hook on Linux, macOS, Windows and in the browser (WebGPU and WebGL2) before any
panel work.]

== Editor client and editor server <clientserver>

The application is split in two halves that talk over one protocol (@editorserver):

```
  web (zap-web, served by the server)   desktop (zap-desktop)
  +-------------------------+           +----------------------------------------------+
  | session list (gateway)  |           | window, file dialogs, recent projects, menus |
  | zap-ui (GPUI views)     |           | zap-ui (GPUI views)                          |
  | zap-client              |           | zap-client                                   |
  +-----------|-------------+           |    | in-process channel                      |
              | WebSocket               | zap-session (editor server) + build         |
              v                         |    | local endpoint for agents, LSP, CLI     |
  editor server (`zap edit --web`       | file system, Git                             |
  or a hosted session)                  +----------------------------------------------+
```

- *Editor client* (`zap-client` plus `zap-ui`): the same code on web and desktop, depending only on
  `zap-protocol`, `zap-scene`, `zap-syntax` and `zap-base` (@crates2). It sends transactions and receives the
  scene, findings and presence as deltas. It keeps the scene locally, so panning, zooming, picking and hover
  never wait for the server; a drag is previewed locally (the parts as a rigid move, the ends of
  their lines and tracks following, copper too close
  to them marked) and confirmed by the server.
- *Editor server* (`zap-session`): the working tree, the build databases, transactions, undo, sessions. It ships
  inside the desktop program and as `zap edit` on the command line; the web build contains no server and no
  compiler.
- *Latency.* The web client is thin; latency-critical tools (drag with shove, interactive routing) run on the
  server and are budgeted end to end: pointer to preview within 16 ms locally and within the round trip plus
  16 ms hosted (@perfbudgets). The client predicts only rigid moves.
- *Shell*: what differs per platform stays outside both halves. Web: connection and the session list.
  Desktop: windows, file system, Git, offline work, the local endpoint that agents and text editors attach to.
- Because all library crates build for WebAssembly, running the server in a browser worker for offline web use
  stays possible later; it is not planned.

Further building blocks, all in Rust: server with `axum`/`tokio`, Git with gitoxide, MCP through the Rust SDK;
WebAssembly modules run in `wasmtime` in the server and desktop processes only (@wasmabi). Modules themselves may
be written in any language that compiles to WebAssembly. A hub, if it is built, would be an ordinary website
with server rendering and embed the same web client (@hub).

== Network and telemetry

No telemetry and no update check. The binary uses the network only through network ports the user invokes
(`zap deps fetch`, `zap supply fetch`, quotes, library import) and the hosted gateway. Crash reports are local
files. Everything else works offline.

== Performance <perfbudgets>

Targets against which the architecture is measured, on a board with 5,000 parts and 50,000 track segments:
recompiling after a single change in under 50 ms; rendering at 60 Hz; incremental DRC while routing. Means:
incremental queries, spatial indexes, tile caches for rendering, parallelism through threads in the server.
The budgets of the editor and hosting architecture, each gated by `zap-bench` or the end-to-end run:

#table(
  columns: (1fr, auto),
  [Path], [Budget],
  [Disk change visible in the UI], [≤ 150 ms],
  [UI transaction on disk], [≤ 50 ms],
  [Pointer to preview (drag, route)], [≤ 16 ms local; ≤ round trip + 16 ms hosted],
  [Resume of a paused hosted session], [≤ 2 s],
  [Cold open of the 5,000-part board, footprints and rules in Zap], [≤ 3 s],
  [Server memory per open context of that board], [≤ 1 GiB],
  [Initial web bundle], [measured first, then fixed (compressed)],
  [MCP `query`, warm], [p95 ≤ 100 ms],
)
