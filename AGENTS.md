# AGENTS.md (zap)

EDA as a compiler, all Rust, browser (WebAssembly) and native. The book is `docs/` (Typst, build: `typst compile docs/main.typ
build/zap.pdf`). What the language means is `spec/spec.md`; where a chapter differs, the specification wins. Chapters 02 to 16 say
how things are, `docs/19-next.typ`, `docs/20-core-rebuild.typ` and `docs/21-pro.typ` why, `docs/17-roadmap.typ` what comes next and
what was decided. Code, comments, commit messages and docs are in English.

Two sides in one repository: ZapDesigner, the program one designs with, and ZapSourcing, the world of parts behind it
(`crates/parts/`, `parts/`, `docs/parts/`). `parts/AGENTS.md` has what holds for the second one only. Who owns what stands in
`docs/parts/22-designer.typ`.

*No collected data in Git.* Answers of distributors, documents of makers, labels, measurements and pictures of websites are not
ours to pass on. They lie outside (`tools/data.py`); offers in examples are made up (`tools/invent_offers.py`). `tools/check_no_data.py`
holds it.

## Layout

```
crates/<layer>/<crate>     members = crates/*/*
  foundation/  zap-base (abi, num, units, color, diag, world) zap-test zap-guest (SDK of WebAssembly modules)
  core/        zap-model (the design IR; field, resolve, schematic)
  lang/        zap-syntax zap-lang (check, query, facts, packages, symbols, incr, text, ide, outcome, lint, project, code, sdk)
               tree-sitter-zap (the grammar for other editors; `src/parser.c` is generated, see its README)
  geom/        zap-geom (sketch, solve, poly, layers, stack, footprint, and the laid-out board and schematic as data)
  engine/      zap-rules (drc) zap-solvers (route, board, pcb, schematic, parts, supply, sim) zap-build (project, target)
  io/          zap-io (gerber, kicad, step; pure, reads and writes bytes)
               zap-distributors (what DigiKey, Mouser, element14 and Nexar are asked and answer; pure)
  view/        zap-scene (scenes, drawing of board and schematic; `render`, the wgpu renderer, behind a feature)
  session/     zap-protocol zap-session (ops, editor) zap-client
  ui/          zap-ui (GPUI; theme, kit, the editor views; the gallery is its example)
  app/         zap (command line, language server, editor server, HTTP and MCP; goldens and benches)
               zap-desktop zap-fs (the file system `World` and `Disk`) zap-wasm (`CodeHost` on wasmtime) zap-typst (documents), all native only
               zap-web (the browser shell: wasm32 only, natively an empty program)
               zap-control (hosted sessions: the service that starts editors in sandboxes, and the gateway)
  parts/       zs-* (ZapSourcing: claims from sources, datasheets, derived artifacts, offers; `zs`, its command line)
parts/         vocabularies, seeds and the web app (a workspace of its own) of ZapSourcing
typst/zap-doc/  the Typst package `@zap/doc` and its templates, embedded by zap-typst
spec/          the language: `spec.md`, the standard library (`std/`), the corpus (`corpus/`, `projects/`) and the reference
               boards (`boards/`)
examples/      projects; `antenna/gen` is a crate (a WebAssembly module)
tools/         repository checks (python3, stdlib only)
```

## Layers: who may depend on whom

A crate depends only on the workspace crates in its row. `tools/check_layers.py` enforces it (CI). Do not add an
edge to make code compile: move the type down, or define a port (trait) in the lower crate.

| Crate | May depend on |
| --- | --- |
| zap-base | (none) |
| zap-test | zap-base (used as a dev-dependency by everyone) |
| zap-guest | zap-base (the SDK of WebAssembly modules; no crate of the toolchain depends on it) |
| zap-syntax | zap-base |
| tree-sitter-zap | zap-base, zap-syntax (tests only; for editors outside this repository, no crate depends on it) |
| zap-model | zap-base |
| zap-geom | zap-base, zap-model |
| zap-lang | zap-base, zap-syntax, zap-model, zap-geom |
| zap-rules | zap-base, zap-model, zap-geom, zap-lang |
| zap-solvers | zap-base, zap-model, zap-geom, zap-lang |
| zap-io | zap-base, zap-model, zap-geom |
| zap-distributors | zap-base |
| zap-build | zap-base, zap-syntax, zap-model, zap-geom, zap-lang, zap-rules, zap-solvers, zap-io |
| zap-scene | zap-base, zap-model, zap-geom |
| zap-protocol | zap-base, zap-scene |
| zap-session | zap-base, zap-syntax, zap-model, zap-geom, zap-lang, zap-rules, zap-solvers, zap-io, zap-build, zap-scene, zap-protocol |
| zap-client | zap-base, zap-syntax, zap-scene, zap-protocol |
| zap-ui | zap-base, zap-syntax, zap-scene, zap-protocol, zap-client |
| zap-fs | zap-base |
| zap-wasm | zap-base, zap-lang, zap-guest, zap-example-antenna (the last two for its tests) |
| zap-typst | zap-base |
| zap-example-antenna | zap-guest (`examples/antenna/gen`, a guest module) |
| zap | zap-base, zap-syntax, zap-model, zap-geom, zap-lang, zap-rules, zap-solvers, zap-io, zap-build, zap-scene, zap-protocol, zap-session, zap-client, zap-fs, zap-typst, zap-wasm, zap-distributors |
| zap-desktop | zap, zap-base, zap-lang, zap-protocol, zap-session, zap-client, zap-ui |
| zap-web | zap-protocol, zap-client, zap-ui |
| zs-* | their rows are in `tools/check_layers.py`; of the crates above only pure ones, and only `zap` may depend on a zs crate |
| zap-control | zap-base, zap-protocol (Unix only; starts `zap` as a program) |

The browser bundle holds no compiler: `zap-web` and `zap-ui` reach none of zap-lang, zap-rules, zap-solvers, zap-io,
zap-build, zap-session and zap over any path of dependencies (the same script checks it).

Third-party dependencies: only what the crate needs, versions pinned in the crate's `Cargo.toml` or hoisted to
`[workspace.dependencies]` once a second crate needs them. Never `anyhow` or `thiserror` in our crates (three of the parts side are older than the rule).

## Architecture rules

- *Ports and adapters.* A replaceable part is a trait (the port) with plain data at its boundary, defined in the
  lowest crate that needs it; implementations (adapters) live elsewhere. No third-party type crosses a port.
- *Pure core.* The library crates (all but zap-ui and the `render` feature of zap-scene) do no I/O, read no clock, no randomness, no environment. Everything comes in
  through arguments or the `World` port (`zap_base::world`). They must build for `wasm32-unknown-unknown`.
- *Determinism.* Same input, bit-identical output on every platform. No `HashMap`/`HashSet` iteration that can
  reach an output (use `BTreeMap`, `IndexMap` with explicit order, or sort). Floats only through `zap_base::num`; no
  `==` on floats (`clippy::float_cmp` is denied). Elementary functions through `zap_base::num::math` (libm), never
  `f64::sin` and friends directly.
- *Geometry is integer.* Coordinates are `zap_base::num::Nm` (i64 nanometers), angles `zap_base::num::Angle` (i64
  microdegrees). Floats appear only in solvers, converted at the boundary.
- *Identity is the path.* No UUIDs or counters as identity of design objects.
- *Data first.* Diagnostics, findings and results are data (`zap_base::diag::Diagnostic`), rendered elsewhere.

## Errors

- Every error type is an `#[inception::error]` enum, one per semantic boundary, with `#[code("crate.reason")]`
  and a static `#[description(...)]`; values go into fields, never into the description. Construct through the
  generated constructors (`MyError::not_found()`), called directly so the location is ours.
- Foreign errors: `#[caused_by(inception)] source: inception::Inceptioned<E>` when they matter in the trace,
  `#[caused_by] source: E` otherwise.
- A user mistake in a design is not an error: it is a `Diagnostic`. A compile returns diagnostics in `Ok`.
- No `unwrap`, `expect`, `panic!`, `todo!` outside tests (lints deny or warn). Skeleton `todo!()` only until the
  package that owns it lands.

## Tests

- Unit tests in `src/<module>/tests.rs` (`#[cfg(test)] mod tests;`), integration tests in `tests/`.
- Corpus tests use the harness in zap-test: `.zap` files with inline expectations under `spec/corpus/`.
- The integration tests of `zap` and `zap-session` are one program each, `tests/it.rs`: a new file in `tests/` gets a
  `mod` line there. `cargo nextest run -p zap --test it <file>::` runs one file. One program per file took 25 GB.
- Property tests with `proptest` for algebraic laws (lattice, interval arithmetic).
- The simulator tests (`-p zap --test it sim::`) need ngspice and fail without it, they never skip:
  `export ZAP_NGSPICE=$(tools/ngspice.sh)` finds it or unpacks a user-local copy; `tools/gates.sh` does this itself.
- The STEP import tests (`-p zap --test it cad::`) need Open CASCADE the same way:
  `export ZAP_OCCT=$(tools/occt.sh)`. Models of manufacturers are fetched, never committed: `tools/gates.sh step`.
  So are the Altium projects that the import is held against: `tools/gates.sh altium`.
- Every crate's tests also compile for wasm in CI (`cargo build --target wasm32-unknown-unknown` of the pure
  crates; tests run natively).

## Running cargo

- Tests with `cargo nextest run --no-fail-fast -p <crates>`, clippy once at the end
  (`cargo clippy --workspace --all-targets -- -D warnings`). Where `cargo gc` is installed, `tools/gates.sh` uses it.
- No `cargo clean`, no ad-hoc `RUSTFLAGS`/`CARGO_TARGET_DIR`.
- All local gates in one command: `tools/gates.sh` (layers, strings, data, boards, spec, samples, nextest, the wasm builds of CI, clippy, deny,
  fmt, fab_check, and the stages `parts-*` where the branch touches the parts side; logs in `tmp/gates/`, summary at the end). `--determinism` adds `tools/wasm_determinism.sh`
  (unit tests, corpus and the `golden` listing of zap natively and on wasm32-wasip1 under wasmtime, compared),
  `--e2e` the browser run; single stages by name (`tools/gates.sh test clippy`). Before landing, this is the
  check; GitHub CI runs the same steps.

## Documentation

- The docs describe what is, not what changed. Whoever changes the language or a tool changes the chapter with it.
- A block of the language ```` ```zap ```` in `docs/` and `spec/` has to parse (`tools/check_docs_samples.py`). The check knows
  the grammar only: compare names and types with `spec/std/` and the corpus before writing them. What is no source of its own
  (a form of the past, a sketch) gets no `zap` tag.
## Comments

Only what the code does not say: why, constraints from outside, invariants no type enforces. Doc comments state
the contract. No narration of changes.
