#import "lib.typ": *

= The Zap language <language>

Zap is the language a design is written in, by hand, by the editor on behalf of a hand user, by a program or
by an agent. This chapter describes its values, modules, the two modes and the ways to change what a module
produced. Fields and requirements (@spec), parts (@parts), production (@production) and geometry (@layout)
build on it in their own chapters; what is frozen is listed in @core, and why Zap is a language of its own is
argued in @host. The exact rules, with every diagnostic, are in `spec/spec.md`; where the two differ, the
specification is right.

== Files and imports

A file is a name space. There is no global one, and only the module kinds of `std::kinds` are known everywhere.

```zap
use std::passive::{Resistor, Capacitor}
use std::units::*                  // bulk import, explicit
use std::iface::{Power, I2C}
use ./regulator::Buck              // relative within the project
use radio::Antenna                 // a dependency named in zap.toml
```

Everything in a file is public until 1.0; there is no `pub` keyword, and a package exports its whole name space
(revisited at 1.0, @fence04). Importing stays explicit, and imports are not passed on. Visibility control can be
added later without breaking sources. Cyclic imports are an error.

A module may be written in one file per facet: the circuit in `x.zap`, the schematic in `x.sch.zap`, the layout in
`x.pcb.zap`, bodies in `x.mech.zap`, documents in `x.doc.zap`. A facet file sees the names of its module and the std
name spaces of its facet without a `use` (@facets04).


== Values, units, intervals

Physical quantities carry a unit; arithmetic with wrong units is a type error. Every quantity is a *range*; an
exact value is the special case of zero width.

```zap
let r = 10kΩ ± 1%            // 9.9 kΩ .. 10.1 kΩ
let vin = 4.5V .. 5.5V
let c = >= 100nF             // open upward
let i = vin / r              // interval arithmetic, unit A
```

Strings are not identifiers: a net is reached through its name in scope, never through text.


== The data model: structs, enums, sugar <datamodel>

Underneath the notation there are only a few kinds of values: numbers, booleans, strings, dates, structs (named
fields), enums (one of several variants, each of which may carry data, as in Rust), tuples, collections, functions,
and opaque values such as curves and fragments. Everything else is sugar.

#decision[Every notation has a plain form][`10kΩ ± 1%` and `4.5V .. 5.5V` are shorthand, not special values. Each
piece of sugar has exactly one plain form, the plain form can always be written by hand, and the IR, the API, the
lock and compiled modules only ever see the plain form.]

#table(
  columns: (auto, 1fr),
  [Sugar], [Plain form],
  [`10kΩ`], [a number, a prefix and a unit of the library],
  [`10kΩ ± 1%`, `5V ± 0.1V`], [`Range { min: 9.9kΩ, max: 10.1kΩ, nominal: 10kΩ }`, `Range { min: 4.9V, max: 5.1V, nominal: 5V }`],
  [`4.5V .. 5.5V`], [`Range { min: 4.5V, max: 5.5V }`],
  [`>= 100nF`, `<= 3A`], [`Range { min: 100nF }`, `Range { max: 3A }`],
  [`3.3V | 5V`], [the union of both; `|` is its own plain form],
  [a port block, the body of a `net`], [`connect` statements],
)

A range is one form for every way a range is written: tolerances, `..` and half-lines are the same kind of set,
and only the bounds take part in arithmetic and narrowing. The nominal is the intended value, carried next to
the set: it feeds display, the value text of the BOM and the nominal simulation run, and it makes absolute
tolerances (`5V ± 0.1V`) ordinary ranges (section 5.3 of the specification). Where a datasheet states only a typical value,
the nominal stands alone: `Range { nominal: 320mV }` is shown and simulated, and no check holds with it.

*Units are sugar too.* `100nF` is a number, a prefix and a unit symbol. Units and prefixes are library
declarations, not syntax, so a domain package can add its own (`U` for rack units, `AWG`, `bar`):

```zap
dim Capacitance = Current ^ 2 * Time ^ 4 / (Mass * Length ^ 2)
prefixes Small = { p: 1e-12, n: 1e-9, u: 1e-6, m: 1e-3 }
unit F: Capacitance = 1 prefixes Small         // the coherent unit
unit mil: Length = 0.0000254                   // a scale
unit °C: Temperature = 1 offset 273.15         // an affine unit
```

#decision[Two unit layers][Rust unit libraries such as `uom` and our own `num-units` check dimensions in Rust's type
system, at Rust compile time. That is the right tool for the Rust side, but the Zap compiler cannot use it for Zap
source: units written in a `.zap` file, including user-defined ones, are only known when the compiler runs. The
compiler therefore has a small unit model of its own: a dimension is a vector of whole exponents over the base
dimensions, a unit is a dimension plus an exact scale (plus an offset for temperatures), and checking is arithmetic on
those vectors. A quantity crossing between Zap and a compiled module does so in coherent units.]

*Numbers are exact.* Literals, unit scales and prefixes are rationals, and `+`, `-`, `*`, `/` keep them so: `1V / 3 * 3`
is `1V`. Only roots, logarithms and trigonometry give an interval that encloses the result (@exactnumbers).

*Enums with data and exhaustive matching.* User types are declared the same way. A `match` must cover every
variant; adding a variant makes every incomplete `match` an error, which is how a library can grow without
designs silently ignoring a new case.

```zap
enum Source {
  Usb,
  Battery { cells: Int, cell: Voltage },
  Mains { voltage: Voltage, frequency: Frequency },
}

fn input_range(s: Source) -> Voltage {
  match s {
    Usb => 4.5V .. 5.5V,
    Battery { cells, cell } => cells * cell,
    Mains { voltage, .. } => voltage * sqrt(2),
  }
}
```

`match` is an expression, so it is allowed wherever a value is. As a statement it applies the block of the first arm
that fits, as `when` applies its block while a condition holds (@pinspec). Structs, enums and functions may take type
parameters, without bounds; there are no traits.

#note[What Typst does here][Typst has many small value types with their own literals: lengths (`2pt`, `1em`),
ratios (`50%`), relative lengths (a ratio plus a length), fractions (`1fr`), angles, colors, `auto` and `none`,
plus arrays, dictionaries and content. Its lesson for us: literals make the common case short, but each one is
an ordinary typed value with fields and methods, not a string. What we do differently: Typst's types are
checked at run time; ours are static, and ours all reduce to structs and enums. (From working knowledge of
Typst, not re-verified.)]


== Modules and components <components>

A module is a function: parameters and ports in, circuit and geometry out. Its first word is its *kind*. `module` is a
block; `component` is a physical part, whose ports are pins and which has one BOM line and one designator per
instance; std adds `board`, `panel`, `package`, `symbol`, `check`, `test` and others, and a project can declare its own
(@nextkinds).

```zap
/// A divider, solved from its ratio and its current.
module VoltageDivider(
  ratio: Ratio,                            // e.g. 0.5 ± 2%
  v_in: Voltage,
  i_q: Current = 50uA .. 500uA,            // quiescent current
) {
  port top: Net
  port tap: Net
  port bot: Net

  let r_hi = Resistor() { a: top, b: tap }   // value still open
  let r_lo = Resistor() { a: tap, b: bot }

  r_lo.value / (r_hi.value + r_lo.value) in ratio
  v_in / (r_hi.value + r_lo.value) in i_q

  out r_total: Resistance = r_hi.value + r_lo.value
}
```

`x in y` and `x = y` are *relations*: they narrow the values they mention. `assert` only checks (@fieldsem). An `out` is
a result that users of the module can read.

Instantiate with named arguments; every port is connected in the block after the call, by a `connect`, or marked `nc`:

```zap
let fb = VoltageDivider(ratio: 0.8V / 3.3V ± 1%, v_in: 3.3V) {
  top: rail.vcc, tap: regulator.fb, bot: rail.gnd
}
```

A port that nothing matches is an error. `_: nc` marks the rest, but not a supply or ground pin: those have to be
named.

Means for wiring large designs:

- *Ambient parameters.* `with rail: p3v3` offers an interface to everything below it. Modules with a parameter `ambient
  rail: Power` take it, unless the call gives an argument. This is sugar for passing it explicitly; the binding is in the
  source and applies to its block or body only (@ambient).
- *Derived modules.* `module Ldo3V3 = Ldo with { vout: 3.3V ± 2% }` fixes some parameters and leaves others open
  (@patches).
- *Module-typed parameters.* A module can take modules (`driver: module(ports: [gate: Net])`), e.g. for exchangeable
  stages. The signature names what the argument must have at least, and `port ..driver` takes over its ports.


== Nets and interfaces

A net is a value of a connection kind (`Net`, declared in `std::electrical`, see @domains). It is created by `net` or as
a port and lives in the module where it is declared.

```zap
net vref is Analog                           // with a meaning
net v3 is Supply { voltage: 3.3V ± 3%, u1.vout, c1.a }   // with a field and its points
connect vref, r1.b, u2.inp                   // two or more points that are one net
connect usb.vcc -> fb -> vbus -> d_rev -> vin   // through the parts, from one net to the next
```

A *chain* `connect a -> r -> b` equals the `connect` statements one would write: into `r`, and on from its other side. The way
through a part stands in its header, `component Diode(..) through anode -> cathode`; a part with exactly the ports `a` and `b` needs no
such clause. Against the way, or through two ports of a larger part, a pair says it: `vbus -> (tvs.cathode, tvs.anode) -> gnd`,
`(q.drain, q.source)`. Any other part in a chain is an error that names its ports. Branches are further statements. The editor
and agents write `connect a, b`; what they take out of a chain leaves its pieces as statements.
An *interface* is a named bundle of nets, other interfaces and fields (@fields). It is the contract through which
blocks are wired.

```zap
interface Power {
  net vcc is Supply
  net gnd is Return
  field voltage: Voltage      // unified and checked on connect
  field current_max: Current
  voltage = vcc.voltage       // a relation holds for every value of the interface
}

interface I2C {
  net sda is I2C.sda
  net scl is I2C.scl
  field speed: Frequency = <= 1MHz
}

interface Usb2 { d: DiffPair, vbus: Power }
```

Connecting two interfaces connects all members of the same name and intersects the fields (`3.0V .. 3.6V` and
`3.3V ± 5%` become the intersection; if it is empty, the compiler reports both locations).

Packing and unpacking as with records:

```zap
let bus = I2C { sda: mcu.pb7, scl: mcu.pb6 }    // pack
let I2C { sda, scl, .. } = bus                  // unpack
connect sensor.i2c, bus                         // connect a whole interface
```

What flows over a net (voltage, current, frequency, meanings) and what a pin provides and requires are fields and
facts; see @spec.

#note[No automatic `GND`][Ground is an ordinary net. A block that needs ground has a port for it (usually via
`Power`). To give ten blocks the same rail, pass an interface or bind it with `with rail: ..`. At every point in the
source it is visible where a net comes from.]


== Design mode: values and arrays <mathcore>

Design mode is the default inside a module. It states what exists; it has no control flow.

- *Expressions* on numbers, quantities and ranges: arithmetic with unit checking, comparison, `min`, `max`,
  `abs`, `sqrt`, rounding, a conditional expression (`if a then x else y`, a value, not a statement), field
  access, indexing, calls to functions. Interval arithmetic carries tolerances through.
- *`let` for values, relations to narrow, `assert` to check.* A `let` names a value once; nothing is reassigned.
- *Facts are calls.* `place(r1, at: (2mm, 3mm))`, `require(u1.en, ..)` or `note(fb, "..")` as a statement adds a fact to the
  design. They are functions of std, not grammar (@facts).
- *Collections instead of loops.* Positional `[T; n]` for uniform repetition and keyed `{K: T}` for anything
  referred to individually (@core); both work the same way below.
- `[T; n]` declares `n` instances at once, and `index` is the key of the element. One rule holds for every statement: where one
  element is expected and a collection stands, the statement applies once per key. That goes for connections, each `->` of a
  chain, port blocks and the arguments of facts, also inside a meaning (`purpose(r_cc, PullDown(r_cc.a))`). A single net connects
  to all elements, two collections in one statement need the same keys, and a map gives each key its own:
  `{ b: {Left: x, Right: y} }`. Operators do not go over collections; a condition on all elements is `r.all((e) => e.value > 1kΩ)`.
  Reductions are members: `sum()`, `min()`, `max()`, `all(f)`, `any(f)`, `len`.
- *`when` guards* apply statements while a condition holds (@pinspec). A guard is a condition on a declaration, not
  branching.
- *Optional parts* stand in a `when` or are not fitted in a context; alternatives across a product family are contexts.

```zap
module LedBar(n: Int = 8, color: LedColor = Red, i_led: Current = 5mA ± 20%) {
  port rail: Power
  port data: [Net; n]

  let led: [Led; n] = Led(color: color)
  let r: [Resistor; n] = Resistor(value: (rail.voltage - led[index].v_f) / i_led)
  connect data -> r -> led -> rail.gnd

  assert n * i_led <= rail.current_max
}
```

Instances in collections get indexed paths (`led[3]`), so layout and lock stay stable when `n` grows. Everything
written in design mode has a source line and can be edited visually. Regular repetition belongs here, not in
code mode, so that a multi-channel design stays editable.


== Code mode <codemode>

Code mode is where logic lives. It appears in two places, both visibly marked: the body of a function (`fn`)
and a `gen` block inside a module. This is the counterpart of Typst's switch between markup and script:
design mode embeds code by calling a function or opening `gen`, and code mode produces design by writing
ordinary design statements, which become a fragment (@fragments).

```zap
module Charlieplex(pins: Int = 3, color: LedColor = Red) {   // n pins drive n * (n - 1) LEDs
  port drive: [Net; pins]

  gen {
    for a in 0..pins, b in 0..pins where a != b {
      let led[a, b] = Led(color: color) { anode: drive[a], cathode: drive[b] }
    }
  }
}

fn parallel(a: Resistance, b: Resistance) -> Resistance { a * b / (a + b) }

/// A decoupling capacitor at every supply pin.
fn decouple(ic: Instance, gnd: Net, value: Capacitance = 100nF ± 10%) -> Fragment {
  for p in pins of ic where is Supply {
    let c[p.name] = Capacitor(value: value) { a: p, b: gnd }
    near(c[p.name], p, max: 3mm)
  }
}
```

What code mode has: `fn` with typed parameters and result, `for` over finite ranges and collections, `if`, `match`,
immutable `let` (a later one of the same name shadows), functions and lambdas `(x) => e` as values, generic structs and
enums, and string interpolation for names and messages. It is statically typed with the same types as design mode, so a
function is checked once, not per call, and units work in formulas.

- Instances created in code mode get paths from their names and indices (`led[1, 3]`); the compiler rejects
  duplicates. Layout and overrides refer to those paths.
- In the UI the output of code mode is read-only: the user changes the code or its parameters, or adds an
  override at a path (@architecture).
- Evaluation is pure: no clock, no randomness, no network. What comes from a file comes through a std function such as
  `import_shape("mech/enclosure.dxf", layer: "BOARD")` or `import_raster("logo.png", width: 15mm)`, and the file is an
  input of the build like the source.

#decision[The fence around Zap][Code mode will not get: `while` or unbounded loops, recursion (also not through a
function value), mutable variables, traits, classes, macros, exceptions, string parsing, concurrency, or any input and
output. The design is read through typed queries (`Resistor where value >= 5kΩ`, `pins of u1`), not through general
reflection. With finite loops and no recursion every program terminates, and a step budget bounds the time. A request
for anything on this list is answered with a compiled module, not with a language feature. The list is the scope
control: Zap describes designs and computes values for them; it is not a general-purpose language. Its standard library
is large (facts, checks, production, geometry), the language small. Why the fence stands where it does is in @fence04.]

#note[What we take from Typst and what we do not][Taken: two modes in one file with a cheap, visible switch;
the product of code is first-class content (here: fragments); purity as the basis for caching; scoped defaults.
Not taken: dynamic typing (Zap is static, because wrong units and pins must be found before a build)
and general recursion (outside the fence).]


== Two tiers: Zap and compiled code <levels>

A module is written in Zap or as compiled code. From the outside both look the same: a name, parameters,
ports. Whoever instantiates a module cannot tell, and need not know, how it is implemented.

#table(
  columns: (auto, 1fr, 1fr, 1fr),
  [Written as], [Contains], [For what], [Editable in the UI],
  [Zap, design mode], [Instances, connections, facts, parameters, relations, collections.], [The
    normal case: circuits, boards, reusable blocks, regular repetition, footprint families.], [Fully: every
    object has a source line. For array elements the choice is "change the rule or add an exception".],
  [Zap, code mode], [Functions and `gen` blocks inside the fence.], [Irregular structure and everyday logic:
    matrices, table-driven part families, value functions (E-series, IPC formulas).], [Output read-only with
    overrides at the use site; the code is edited as text, in the browser too.],
  [Compiled code], [Rust (or any language that can produce the interface), compiled to a WebAssembly module.], [Real
    algorithms: antennas, coils, optimized geometry, heavy numerics.], [As code mode; the code is built outside the
    editor.],
)

A static module is made parametric by introducing a parameter, and a `gen` block can be added to a
module without touching its users. Compiled code is a different implementation behind the same signature.

#decision[Compiled code is WebAssembly][A compiled module is declared in Zap (its signature) and implemented in a
WebAssembly module with a fixed interface: parameters in, results and facts out. The declaration names the file and its
checksum, so the same module runs in the editor, on the command line and in CI. Code mode is the interpreted counterpart
for logic that does not justify a build.]

```zap
extern module MeanderAntenna(
  f0: Frequency,
  path: Curve,                     // the line to follow, drawn in the layout or imported
  width: Length = 0.5mm,
  ambient stackup: Stackup,        // bound by the board with `with stackup: ..`
) -> [layout] from wasm("lib/antenna.wasm", sha256: "9f2c..") {
  port feed: Net
  out f_est: Frequency             // reported back, so a design can assert it
}

let ant = MeanderAntenna(f0: 2.45GHz, path: spine) { feed: rf.tx }
```

```rust
// gen/src/lib.rs, built with `cargo build --release --target wasm32-unknown-unknown`
use zap_guest::{Fact, Fragment, Quantity, exports, record};

record! {
    pub struct Pads { count: u32, pitch: Quantity }
}

exports! {
    /// `extern module Comb(pads: Pads) -> [layout] from wasm(..) { port a: Net }`
    fn Comb(pads: Pads) -> Fragment {                     // typed input in, value out
        if pads.count == 0 {
            return Err("a comb needs a pad".to_owned());  // the finding `wasm.error` at the instance
        }
        Ok(Fragment::default().fact(Fact::new("Copper").field("net", "a")))
    }
}
```

#decision[Every module is a pure function][In Zap and in compiled code alike a module has one input and one
output: parameters in, a fragment out. No module reads or changes anything else: no shared state, no
globals, no access to the surrounding design, no input or output. Purity is what allows caching by input, running
modules in parallel and in any order, rebuilding only what changed (@construct), sandboxing, and reproducible builds.]

Purity is about construction, not about electricity. Ports have no direction: a module contains *relations*
between fields (`v_io = vcca.voltage`), and the resolver narrows them in both directions after all fragments
exist (@resolver). So the pipeline has two clean halves: pure functions build structure and relations from
parameters; one engine solves the relations across the whole design.

One consequence needs a rule. A module cannot look at settled values of its surroundings while it is built,
because those depend on its own output. If structure must depend on such a value (a regulator that adds a
second output capacitor above 2 A of load), the value is declared as a `resolved` parameter. The compiler then
elaborates in rounds: build, settle, rebuild what asked for settled values, at most eight times, with an error if the
design does not come to rest. Everything else stays single-pass.

Rules that keep compiled modules compatible with the rest of the concept:

- *Same contract.* The signature is Zap: typed parameters with units and ranges, typed ports. The type
  checker, the resolution and the UI treat the module like any other.
- *Pure and sandboxed.* No file system, clock, randomness or network; memory and instructions are bounded by `[limits]` in
  `zap.toml`. Same input, same output, on every platform.
- *Accepted by a person.* A module runs only if its checksum stands under `[trust]` in `zap.toml`. No tool lets a program
  or an agent accept one.
- *Cached.* The result is memoized by checksum, parameter values and limits, so a compiled module costs nothing
  while its inputs do not change.
- *Not reversible.* The UI cannot write a dragged track back into an algorithm. Output of compiled code is
  therefore read-only: change its parameters, or override individual facts at the use site.

#table(
  columns: (auto, 1fr, 1fr),
  [Language], [How it compiles], [Assessment],
  [Rust], [Directly to WebAssembly; the crate `zap-guest` generates the export and the encoding.], [First-class and
    implemented; small modules, no runtime.],
  [JavaScript/TypeScript], [Bundled with an embedded engine into one WebAssembly module.], [Feasible with
    existing tooling (unverified); modules of several megabytes; the natural bridge for tscircuit users.],
  [Python], [Bundled with an embedded interpreter into one WebAssembly module.], [Feasible with existing
    tooling (unverified); larger and slower; attractive because much engineering code and atopile heritage are
    Python.],
  [Anything else], [Any language with a WebAssembly target that can implement the interface.], [Free of charge
    once the interface is stable.],
)

The interface is small on purpose: bytes in, bytes out, in a deterministic encoding (section 6.7 of the
specification). A description in the WebAssembly component model (WIT), from which an SDK per language is generated,
follows when a second language needs it. Building a module is the job of its author, not of `zap`: a package ships the
`.wasm` next to its Zap signature, so a design with compiled modules needs no compiler (@nextwasm).

#note[Why not make the whole language Python or JavaScript][Because then every module would be code: not
reversible, so no visual editing that writes back to source, and no static view of a design without executing
arbitrary code. The two modes keep the common case declarative and editable and make full code the explicit,
contained exception.]


== Fragments, `default` and `transform` <fragments>

Two ideas taken from Typst (@prior): content as a value, and rules that apply to everything that matches.

*Fragments are values.* A function with the result `Fragment` returns the instances, connections and facts its
statements build. A fragment can be passed to a function, added to another (`f + g`) and transformed. A call that
returns one, written as a statement, adds it to the module, and its instances get their paths there:

```zap
decouple(u1, rail.gnd)
decouple(u2, rail.gnd, value: 1uF ± 10%)
```

*A fragment has facets.* What a module puts out is not one kind of thing. It is a bundle of typed facets, and a module
produces any subset of them:

#table(
  columns: (auto, 1fr),
  [Facet], [Content],
  [`circuit`], [Instances, nets, fields, relations, requirements.],
  [`schematic`], [Where symbols stand, wires and labels; a symbol is a module that draws one.],
  [`layout`], [Pads, copper, placement, keepouts on layers; a footprint is a `package` that produces this facet and
    a body.],
  [`body`], [3D solids and mechanical features (@realize).],
  [`doc`], [Drawings, sections, tables.],
  [`model`], [Behavior for simulation.],
)

Sketches and shapes are values, not a facet: they become part of a design when a fact uses them. Requirements, notes
and waivers are facts of any facet. The kind of a module says which facets it may produce, and the header may narrow
them; the type checker enforces both:

```zap
extern module Spiral(turns: Int, width: Length) -> [layout] from wasm("lib/coil.wasm", sha256: "51de..") {
  port a: Net
  port b: Net
}

fn guard_ring(ground: Net, around: Region, width: Length) -> Fragment {
  zone(ground, on: top, area: around.offset(2 * width) - around.offset(width))
}
```

A facet that a module does not state is supplied by tools: a block without a symbol gets a generated box, a circuit
without a layout gets unplaced parts, a part without a model gets an ideal stand-in that the coverage report names. A
view in the editor (schematic, 2D, 3D) is simply the rendering of one facet of the whole design.

*`default` gives scoped defaults.* It sets a parameter of every matching instance in the module and below, unless the
instance or something further out says otherwise. It is a start value, not a bound: an argument beats it.

```zap
default Resistor(tolerance: <= 1%, package: Chip(I0402))
default Capacitor(dielectric: X7R | C0G)
default Capacitor(dielectric: C0G) where value <= 1nF    // narrower, by a condition
```

A company keeps its preferences in a context that its projects extend; what a fab can make are values of `std::fab`
that a context names (@production).

*`transform` rewrites all matches.* It expresses "wherever X appears, also do Y":

```zap
transform instances where has_port(self, Power): (ic) => { ic; decouple(ic, ic.power.gnd) }
```

What a transform creates gets a path derived from the match, so it can be placed and overridden like any other object;
to change the rest, change the rule (@patches).


== Overrides: changing what a module produced <override>

Whatever a module produces, static, parametric or code, can be changed from the outside. Without that,
every library block is either exactly right or has to be forked. Overrides appear throughout this document;
this section defines them.

A module is already a macro in the useful sense: a function that expands into design. It is a hygienic one
(names inside do not leak, nothing outside is captured implicitly), and its expansion is data, an instance tree
with stable paths. An override is therefore not a new language mechanism like reflection or syntax macros; it
is a *patch on that tree*, addressed by path or by a query, applied after the module has been built and before checking.

```zap
let ch: [Channel; 8] = Channel(gain: 10) { inp: inputs, o: outputs }

override ch[3].r_fb { value: 12kΩ ± 0.1% }              // set parameters of one instance
override ch[*].c_in = Capacitor(value: 1uF, dielectric: C0G)   // replace an instance, same ports
override ch[3]#place@r_fb { at: (14.2mm, 3mm), rot: 90deg }    // change a fact: move it in the layout
override ch[5].led { fitted: false }                    // leave it off the board
override disconnect(ch[0].r_fb.a, ch[0].u.fb)           // cut a connection (always reported)
```

#table(
  columns: (auto, 1fr),
  [Rule], [Why],
  [Written at the use site, in design mode.], [The UI writes an override when the user edits generated output
    ("add an exception" in @architecture). It is an ordinary source line in the diff.],
  [Typed and checked.], [A replacement must offer the ports the original had. The patched result goes through
    the resolver and all checks like anything else; an override is not a waiver, and a bound the design states still
    holds.],
  [Outermost wins; it replaces instead of narrowing (@core).], [Fields are otherwise only narrowed
    (@refine). An override replaces, so it is explicit, carries its location, and is listed in the coverage
    report.],
  [A path that no longer exists is an error.], [When a library update renames `r_fb`, the override must not
    silently stop applying. (A query may match nothing.)],
  [Private parts can be sealed.], [`sealed let` marks internals (a safety-relevant clearance, a certified RF
    section). A patch of them needs a waiver with a reason.],
)

Three related forms use the same patch:

- *Derived modules* (prototype style): `module FastChannel = Channel with { r_fb.value: 4.7kΩ, u = Opa1612() }` names a
  patched module so it can be reused. No inheritance hierarchy, just a module plus a patch.
- *Contexts* carry the patches of one edition, prototype or series (below).
- *`default` and `transform`* (@fragments) are patches selected by a query.


== Transforms: a wrapper rewrites what it wraps <transform>

Path overrides change named places. Whoever instantiates a module must be able to do more: take the complete output and
rework it at the level of meaning, not of text. Since a fragment is a first-class value (@fragments), this needs no new
mechanism: a function takes the fragment and returns the result, and `transform` applies it.

```zap
/// Series resistors at every signal port, and better capacitors.
fn hardened(f: Fragment) -> Fragment {
  f.replace(Capacitor, (c) => c with { v_rated: >= 10V })
    .insert_series(ports where is Signal, Resistor(value: 22Ω ± 5%))
}

module HardChannel() {
  port inp: Net is Signal
  port o: Net is Signal
  let ch = Channel(gain: 10) { inp: inp, o: o }
  transform all: hardened
}
```

What a transform may do, all on the semantic model (instances, nets, fields, facts):

#table(
  columns: (auto, 1fr),
  [Operation], [Examples],
  [Select], [Queries as everywhere else: by type, field, meaning, port, path pattern; `all` for the whole fragment.],
  [Change parameters], [`(c) => c with { .. }`],
  [Replace], [An instance by a call of another module or by a whole sub-circuit; its connections go to the ports of the
    same name.],
  [Rewire], [`insert_series` cuts the net at a port and joins both sides by a part with two ports.],
  [Add], [Any design statements next to the original: `(ic) => { ic; decouple(ic, gnd) }`.],
)

Transforms keep the language honest in four ways:

- *Functions, not mutation.* A transform takes a fragment and returns a new one. Nothing reaches into another
  module from the outside; only whoever instantiates a module can transform it. Evaluation stays pure
  and cacheable.
- *Checked after, not trusted.* The result goes through the resolver and every check. A connected port without a
  successor, or a new port that nothing matches, is an error at the transform.
- *Provenance survives.* Every object in the result records where it came from: untouched (original source
  location), changed (original plus the transform), or created (the transform; its path is that of the match, `#`, the
  name of the function and its own name). Untouched objects keep their paths, so layout, overrides and the UI still reach
  them, and editing one in the UI still writes to the inner module's source. Created objects are read-only in the UI,
  like any output of code mode.
- *`sealed` holds.* Sealed internals pass through a transform unchanged.

Transforms of one scope run in source order, after its patches, inner scopes first. `override` is the special case that
the UI can write: one path, one change. Queries without a transform remain the read-only reflection used by checks.

#decision[Full transformation by the wrapper, no syntax macros][Whoever instantiates a module can completely rewrite its
output, semantically, as a pure function on fragments. What stays outside the fence (@codemode):
macros that generate source text, and code that changes a module it did not instantiate. The first breaks
write-back and error locations; the second makes it impossible to say who is responsible for an object.
Detaching (copying an expansion into the own source) remains available when a design should stop following
its origin.]

#risk[Power against editability][Everything a transform touches is no longer directly editable in the UI,
and heavy use makes a design hard to follow. Countermeasures: provenance shown on every object ("from
`Channel`, changed by `hardened`"), and the graphical diff showing the
effect of a transform change on the elaborated design, not only on the source.]

== Variants are contexts

```zap
context Base { root: Main() }
context Pro extends Base {
  root: Main(leds: 16)
  override psu.buck { i_max: 3A }
}
context Lite extends Base {
  override radio { fitted: false }
}
```

A member of a product family, a prototype and a series are the same thing: a *context*, which names the root module with
its arguments, the quantity, the fab and assembly profiles, and patches (@contextsem, @production). The compiler builds
each context completely, so ERC and DRC hold for each.


== Documentation and tasks inside the design

```zap
/// Feedback of the buck regulator. Values per datasheet section 8.2.
let fb = VoltageDivider(ratio: 0.8V / 3.3V ± 1%, v_in: 3.3V) { top: v3, tap: buck.fb, bot: gnd }

note(fb, "Adjust the ratio for the 5 V edition")
todo(fb.r_hi, "Recheck the tolerance chain with Vref", who: "charlie", due: 2027-01-15)
waive("net.merged", at: agnd, because: "star point at the regulator, see the layout note")
```

- `///` is documentation and appears in the schematic, in documents and in tooltips.
- `note`, `todo` and `waive` are facts of `std::design` with an anchor (an instance, a net, a pin). Notes and tasks are
  shown in schematic and layout and kept as a list. Closing one is a text change and thus a commit. A waiver needs a
  reason, may have an expiry (`until:`), and is reported when it suppresses nothing.
- Texts that people read may be translated (`text("Enable", zh: "使能")`, tables of translations); names never are.
- Ephemeral discussion (review comments) lives outside the repository (in the Git host, or a hub if one is built).


== Error culture

The compiler reports with source and path, e.g. "`sensor.i2c.speed` (at most 100 kHz, from `bme280.zap:12`) and
`mcu.i2c.speed` (at least 400 kHz, from `board.zap:40`) have no common value". Every finding has a stable code with an
entry in section 17 of the specification, and where the repair is unambiguous it carries the fix. For unsolvable
constraints it names a minimal conflicting set.


== Language tooling

#note[A linter in the spirit of Clippy][`zap lint` holds what is legal but suspicious, at levels a project sets under
`[lints]`, with automatic fixes where the fix is unambiguous (`--fix`): imports and `let`s that nothing reads, and
non-ASCII spellings in a project that asks for ASCII. The list is short on purpose: what the language itself can refuse
(an unmatched port, an unused waiver, an arm of a `match` that cannot be reached) is a finding of the compiler, not a
lint. Lints are about the source; findings about the design stay in the checks (@verification).]

`zap fmt` (one canonical format), `zap lint`, completion, go to definition and rename across paths including layout and
lock in the editor, `zap doc`, `zap test` (assertions, example instances and simulated tests, @testing).
