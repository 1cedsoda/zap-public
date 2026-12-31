#import "lib.typ": *

= Appendix: why Zap is its own language <langdecision>

The record of how the language decision was reached. The result is in @language and @core. Historical record: spellings and terms are those of languages 0.1 to 0.3 (`~`, components, design files without functions); language 0.4 is @nextlang and @langsem.

== Why a language of our own

#table(
  columns: (auto, 1fr, 1fr),
  [Option], [For], [Against],
  [Adopt atopile (`.ato`)], [Existing language, packages, users.], [Compiler in Python, does not run sensibly as
    WebAssembly inside the editor. No layout in the language. We would be bound to someone else's decisions.],
  [TypeScript/JSX like tscircuit], [Familiar language, lots of tooling.], [Arbitrary code: not reversible. The UI
    cannot reliably write a moved component back into the source.],
  [JSON/XML/YAML], [Trivial to read and write.], [No abstraction: no parameters, no loops, no types. Exactly the
    state we want to replace.],
  [Embed Python/Rust], [A full language.], [Not deterministic, not sandboxable without effort, not reversible.],
  [*Own language Zap*], [Tailored to reversibility, determinism and constraints. Compiler in Rust, runs
    everywhere.], [Cost of compiler, language server, docs. A new language has to be learned.],
)

#decision[Own language][Zap is one statically typed language with two modes, after the model of Typst
(@prior): a declarative *design mode* that the UI can write, and a small, pure *code mode* for logic. Every file
always evaluates, in bounded time, to the same result. Heavy algorithms are compiled code components written in
Rust (@levels). atopile gets an importer instead of becoming a dependency.]

Two properties drive the design:

- *Reversibility.* Every instance, connection and placement has a unique location in the source. The UI changes
  exactly that location and leaves comments and formatting alone (lossless syntax tree).
- *Stable identity.* Every instance has a path made of names (`board.psu.r_hi`, `leds[3].r`). Layout, comments,
  lock file and diffs refer to paths, never to counters or random IDs.


== Building on an existing language instead <host>

Writing a language is expensive, so the alternative has to be weighed honestly: use an existing language as the
front end and build only the design model around it. Research as of 14 December 2026; sources in @prior.

What a front end has to deliver, from the goals of the project:

+ *Runs inside the editor*, in the browser and offline, with feedback while typing.
+ *The UI can write back.* A drag in the layout becomes a minimal, predictable text edit.
+ *Safe to open.* Building a foreign project must not run arbitrary code on the machine.
+ *Typed.* Wrong pins, units and interfaces are found before anything is built.
+ *Good for agents*: familiar syntax, fast edit and check loop.

#table(
  columns: (auto, 1fr, 1fr),
  [Front end], [For], [Against],
  [Rust only (ZapDesigner as a Rust framework)], [Real Rust type safety, no language to invent, best tooling,
    full power. The core needs a Rust builder API anyway.], [Fails 1 to 3: a design change needs a Rust
    toolchain and a compile (seconds or more, and no practical compiler inside the browser, unverified), the UI
    cannot write a drag back into arbitrary Rust, and a build runs build scripts and macros of every dependency.
    Units and intervals are checked on values at elaboration in any case, so Rust's types cover less of the
    domain than it seems.],
  [Starlark (the `starlark` crate by Meta)], [Deterministic by design, embeds in Rust, ships parser, evaluator,
    linter and language server, optional type annotations. Python-like, so agents know it. Diode's Zener proves
    it for circuits: components, nets, interfaces and physical quantities on top of Starlark, toolchain in
    Rust.], [Dynamically typed; the type extension is gradual. No unit literals (quantities become strings or
    calls). Arbitrary code is again not reversible unless design files are restricted.],
  [Nickel], [Written in Rust, gradual typing plus contracts, record merge fits "generic part plus
    constraints", has a WebAssembly build.], [Contracts are checked at run time. Unfamiliar syntax for people
    and agents. Embedding custom domain values is unverified.],
  [KCL], [Written in Rust, statically typed schemas with constraints, Python-like, compiles to WebAssembly.],
    [Built around cloud configuration; extending it with our own value types and getting a lossless syntax tree
    is unverified.],
  [CUE], [Types, constraints and values are one lattice, which is exactly our model of generic and concrete
    parts.], [Reference implementation is in Go; no Rust implementation known to us (unverified). We take the
    idea, not the code.],
  [TypeScript], [Static types, the language agents know best, tscircuit as precedent.], [Needs a JavaScript
    engine and a type checker inside a Rust core; neither exists in Rust at production quality as far as we know
    (unverified).],
  [Own language Zap], [All five requirements by construction; unit literals, intervals, `~` connections.],
    [Parser, type checker, language server, formatter, docs: the largest single cost in phases 0 to 2.],
)

No existing interpreted language gives Rust-level static typing together with requirements 1 to 3. The static
candidates (Rust, TypeScript) fail on running inside the editor; the embeddable ones are dynamic or gradual.
What the comparison does show is that the language is the wrong place to start.

#decision[Model first, language second][The product is the design model, not the syntax. Phase 0 builds the
core as a Rust library: typed design graph, units, constraint lattice (after CUE: a type, a range and a value
are the same kind of thing), elaboration, checks, with a Rust builder API (`zap-sdk`). Designs in tests and the
first examples are written in Rust against that API; this is also the API of code components (@levels). Every
front end, whichever we pick, only produces this model.]

Storage and UI editing need a text form that is not arbitrary code. The build system Bazel shows a split that
fits: `BUILD` files are Starlark restricted to declarations and are edited reliably by tools, while logic lives
in separate library files. Applied here:

- *Design files* are declarative: instances, connections, placements, properties, bounded repetition. The UI
  writes them. No user-defined functions, no loops.
- *Library files* hold logic (generators, calculations). The UI shows their output read-only, with overrides
  at the use site, exactly like code components.

#decision[One language with two modes, plus Rust][No second scripting language. Starlark was the strongest
candidate, but it would bring a second type system (gradual, without units), a binding layer for every design
value, split error messages and tooling, and a dependency built for another product. Typst shows the
alternative: one language in which a declarative mode and a scripting mode sit side by side with a visible
switch between them. The Bazel split maps onto the modes instead of onto files: design mode is what tools
edit, code mode is where logic lives. The cost is an evaluator of our own; it stays small because code mode is
fenced (@codemode) and everything beyond the fence is Rust.]

