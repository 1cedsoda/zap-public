#import "lib.typ": *

= Language, contexts, production and the workbench in depth <next>

The design in depth: why the language, the contexts, the production settings, the sessions and the views are as they are. The
foundation (query core, build graph, small grammar, geometry as values, pinned results, exact numbers, rules in Zap, crates) is
@corerebuild. Where a detail differs from `spec/spec.md`, the specification wins. @nextsamples shows whole pieces of source, before
and after the change to language 0.4.

The ideas fall into six groups, and the chapter follows them:

#table(
  columns: (auto, 1fr, auto),
  [Group], [Ideas], [Section],
  [Language 0.4], [Modules with kinds instead of components; a declarative module shape; a
    keyword instead of `~`; exhaustive port matching with `nc` and a rest marker; `default` and `transform` rules with
    output transformers; multilingual text and translation modules; affinity rethought; the rule that nets
    do not teleport; patterns], [@nextlang],
  [Contexts and designators], [Contexts as inheritable values that choose the root, fit parts and set the target and the
    designator scopes; designators rendered per scope, with pins; printed versus assembly designators in
    panels], [@nextctx],
  [Production], [Production stages (fab, assembly, hand), quantities, MOQ, quote ranges, quote providers as a
    port, layered part libraries including JLCPCB private libraries], [@nextprod],
  [Project, files and sessions], [The file system as a peer of the editor; `zap edit --web`; hosted editing
    in E2B sandboxes; project root and dependency projects; git-aware files; the graphical diff with stable
    layout; source pointers; file renderers; precompiled WebAssembly modules], [@nextproject],
  [Views], [Workbench with left and right docks and a split centre; view toolbars; anti-aliased canvases,
    rulers and grid; net-coloured layout and ratsnest; focus rendering; puzzle-piece sheet symbols; interface
    buses; inline expansion of submodules; English and Chinese UI with a localized inspector tree], [@nextviews],
  [Integration and import], [Typst: Zap data in Typst documents, documentation templates, Typst files in the
    editor; DXF and SVG import; raster import with vectorization], [@nextio],
)

#note[Terms in this chapter][From here on *module* means what the earlier chapters call a component: a pure
function from parameters to a fragment. *Component* is reserved for a module of the kind `component`, a
physical part that appears in the BOM and gets a designator (@nextkinds). A source file is a *file*; it is
still the unit of `use`. The earlier chapters keep their wording until the language 0.4 rewrite renames them.]

== Language 0.4 <nextlang>

The language has grown by accretion through spec 0.3: `param`, `port`, `net`, `let`, `~`, `for`, `affinity`,
`place` and `assert` stand side by side in one body, and a reader has to scan a whole module to learn what goes
in, what is inside and what comes out. Language 0.4 keeps every semantic decision of @core (unordered
declarations, path identity, phases, the lattice, symmetric connection with derived net names, frames, files)
and changes spelling and structure so that a module reads top to bottom as: inputs, interface, content,
wiring, rules, results.

#decision[No compatibility before 1.0][A change of the language replaces the old form everywhere: no edition switch, no deprecated
spelling, no migration command. Every compatibility path is code, tests and text that slows down everything after it. The edition
mechanism of @core "Versioning" starts with 1.0.]

=== Modules and module kinds <nextkinds>

In the PCB industry a component is a physical part. Zap used the word for every block, which makes "a
component with subcomponents" sound like a part with parts inside. Language 0.4 renames the construct.

```zap
module VoltageDivider(ratio: Ratio, i_q: Current = 50uA .. 500uA) { }      // a block
component Ap2112k33() { }                                                   // a physical part
package Sot23_5() -> [layout, body] { }                                    // land pattern and body only
symbol OpAmpSymbol() -> [schematic] { }                                    // a drawing only
context Proto extends Default { }                                           // a build context (@nextctx)
translations Zh: zh for std { }                                             // a translation module (@nexttext)
```

#table(
  columns: (auto, 1fr, 1fr),
  [Kind], [Is], [Consequences],
  [`module`], [The default: a block of circuit, layout and rules.], [No BOM line, no designator of its own;
    drawn as a block symbol (@nextsheet); may be a designator scope.],
  [`component`], [A physical part: a leaf whose ports are pins with pads.], [One BOM line per instance,
    one designator, a symbol; selected by the sourcing solver. A component may not create child instances
    other than packages and symbols (error `kind.component_children`).],
  [`package`], [Land pattern and body (today's footprint modules).], [Produces only `layout`, `body`, ports;
    no circuit facet.],
  [`symbol`], [A schematic drawing.], [Produces only `schematic` and pin anchors.],
  [`board`, `panel`], [The physical board and the production panel.], [A board has an outline and a stackup
    and is the default print designator scope; a panel instantiates boards (@build).],
  [`context`], [A build context: the root, fitting, production settings (@contextsem).], [A value of the std
    struct `Context` plus a patch list; no facets, no ports; selected by the CLI and the editor; inherits by
    struct update.],
  [`check`, `test`], [Modules that only state rules or tests over another module.], [Never in the BOM; run
    by `zap check` and `zap test`; body in code mode.],
  [`quote`], [A quote provider's pricing rules (@nextprod).], [Code mode; no facets.],
  [`translations`], [A table of translated strings.], [Only data (@nexttext).],
)

- A kind is a word in front of the name; the kernel knows the kinds
  `module` and `component` (BOM and designators depend on them), `context` (it carries a patch list,
  @patches) and the facet restrictions; the rest is std. This keeps @core's kernel boundary: the
  PCB-specific kinds (`package`, `board`, `panel`) are declared in std.
- *Declaring a kind.* std declares a kind with the kernel form `kind`, which may set exactly these
  properties: the facet signature, allowed children, body mode, BOM and designator participation, the
  default connection kind of `net`, and a subject clause:

  ```zap
  kind package: facets: [layout, body], children: none, body: design
  kind board: facets: [circuit, schematic, layout, body, doc], net: Net, designator_scope: print
  kind check: facets: [], children: none, body: code, subject: [medium, facet]
  ```
- *Subject clause.* `for <subject>` after the header names what a `check`, `test` or `translations` module
  is about: `check Range for electrical`, `test LdoStartup for Main`, `translations Zh: zh for std`. It is
  the only meaning of `for` besides the code-mode loop.
- *Module-typed parameters.* A parameter may be a module with a structural signature (`inner:
  module(ports: [a: Net, b: Net])`); `port ..inner` takes over its ports. Checked per instantiation
  (@fence04).
- Rewrite of our sources: a `component` whose body creates no child instances and that has a package stays
  `component`; every other becomes `module`; footprint generators become `package`.

#decision[`module` for blocks, `component` only for physical parts][The keyword `component` is kept, with
its industry meaning. Rejected: one keyword with a `kind:` field only (the most frequent distinction would be
invisible in the header), and renaming parts to `part` (collides with the concrete manufacturer part of
@parts, which stays "part").]

=== The shape of a module: inputs, interface, content, wiring, results

Typst's lesson is that a function shows its inputs in its signature and its result as its body. A Zap module
gets the same: parameters move into the header, and the body is organized in sections that the formatter
enforces (declarations stay unordered, @core; the sections are presentation, not semantics).

```zap
/// `n` LEDs, each through a series resistor sized from the rail and the LED's forward voltage.
module LedBar(
  n: Int = 4,
  /// The LED current every part combination must give.
  i_led: Current = 5mA ± 30%,
) {
  // Interface
  port rail: Power
  port data: [Net; n]

  // Content
  let led: [LtstC191kgkt; n] = LtstC191kgkt() { anode: r[index].b, cathode: rail.gnd }
  let r: [Resistor; n] = Resistor(value: led_resistor(rail, led[index], i_led), package: Chip(I0402)) {
    a: data[index],
  }

  // Rules
  assert n * i_led <= rail.current_max

  // Results
  out i_total: Current = n * i_led
}
```

#table(
  columns: (auto, 1fr),
  [Section], [Holds],
  [Header], [Parameters (`name: Type = default`), with doc comments. There is no `param` statement. A
    parameter is phase 1; a range-typed one is also the initial must set of a field of the same name;
    `resolved` and `ambient` mark parameters read after settling or bound by the surroundings (@fieldsem,
    @ambient). A default is a constant; it never reads the surroundings.],
  [Interface], [`port` declarations.],
  [Nets], [`net` declarations, with their members (below).],
  [Content], [Instances (`let x = M(..) { .. }`), values, `with` bindings, `gen` blocks.],
  [Wiring], [`connect` statements that are not part of an instance or net declaration.],
  [Rules], [Relations, `assert`, patches (`default`, `override`, `transform`, @patches) and the circuit fact calls of std (`require`, `provide`, `purpose`, `waive`, `note`, `todo`; @facts). Placement facts are in `x.pcb.zap` (@facets04).],
  [Results], [`out` declarations: phase-2 fields the module exposes to its users (`bar.i_total`), initialised
    as a must bound and narrowed by relations like any field; not patchable (@fieldsem). They replace the
    body `field` declarations that were meant as outputs.],
)

The UI uses the same sections: the inspector of a module shows parameters, ports, nets, content and results as
the top-level groups of its tree (@nextinspector), and the code view folds by section.

#decision[Sections by convention, not by block syntax][Rejected: mandatory blocks (`ports { .. } parts {
.. }`), because they add indentation and braces to every module and make a one-line edit by the UI move text
between blocks. The formatter sorts statements into the sections and prints a section comment; a statement in
the wrong section is moved, never an error. Parameters move into the header because they are the one thing a
caller must know.]

=== Connecting without `~`

`~` appears on almost every line of a real design (the sensor node has 64). Language 0.4 makes connection
part of the declarations it belongs to, and keeps a keyword for the rest.

```zap
// 1. At instantiation: the port block (exists today), now the main form.
let ldo = Ap2112k33() { vin: vin, vout: v3, gnd: gnd, en: vin, _: nc }

// 2. At the net: the net lists what it joins.
net gnd is Return { usb.gnd, j_usb.pin[Gnd], j_usb.pin[Shield] }
net v3 is Supply { voltage: 3.3V ± 3%, ldo.vout, mcu.iovdd, sensor.vdd }

// 3. Anywhere else: the keyword.
connect usb_d.p, j_usb.pin[Dp1], j_usb.pin[Dp2]          // one net, any number of points
```

- Collections in port blocks, net bodies and `connect` broadcast element-wise by key; a scalar joins every
  element (@broadcast).
- `connect a, b, c` is n-ary and means `a ~ b ~ c`; order is meaningless (@core). Its plain form is
  `connect([a, b, c])`.
- A net body mixes field narrowings (`voltage: 3.3V ± 3%`, the existing form) and members (bare net points).
  The parser tells them apart by the colon.
- `~` no longer exists, and neither does `affinity a ~ b` (@nextaffinity).
- Drawing a wire in the schematic writes into the port block when the wire ends at a pin of an instance whose
  port block can take it, else a `connect` (@sessions, write-back rules unchanged).

#decision[`connect` replaces `~`; frozen semantics unchanged][@core "Connecting" fixed the meaning, not the
spelling (@language: "Spellings may change; the semantics are the decision"). The meaning stays: symmetric,
unordered, derived net names, no implicit net. What changes is the spelling of the statement and two new
places for it (net bodies). Rejected options: keeping `~` as an equal alternative (two spellings for the most
common statement); `--` or `<->` (still operators, still on every line); a `wire` keyword (collides with the
schematic `wire` statement that draws).]

=== Exhaustive port matching

@core says an unconnected port is written `nc` or is a finding. Language 0.4 makes it exhaustive, like
`match`: every port of every child instance and every port of the module itself is accounted for.

```zap
let u1 = Rp2040() {
  iovdd: v3, dvdd: vcore, gnd: gnd,
  qspi: flash.qspi, xin: y1.a, xout: y1.b,
  gpio[0..4]: bar.data, gpio[26]: sense,
  _: nc,                                      // every port not connected anywhere in this module
}
let j = PinHeader(n: 4) { pin[0]: gnd, pin[1]: v3 }   // error: pin[2], pin[3] unmatched
```

- *Rule.* At the end of elaboration of a module, every port of every child instance must be connected by
  some statement of this module (its port block, a net body, a `connect`, a pin assignment) or be marked
  `nc`. Otherwise error `connect.unmatched` at the instance's `let`, listing the unmatched ports, with a fix
  that adds them as `nc` or adds `_: nc`. The check is semantic (a port connected by a later `connect` counts),
  so the port block is not required to be complete.
- *Rest marker.* `_: nc` in a port block marks every port of that instance that no statement of the module
  connects. It is the "nc else" of the request; `_` is the wildcard of `match`. A lint
  (`connect.rest_hides`) warns when `_: nc` covers a supply or return pin (a forgotten ground is the classic
  error), and the inspector lists what the rest marker covers.
- *Own ports.* Every port of the module must reach at least one pin inside it, or be declared `port x: Net =
  nc` (a reserved pin of a connector module). Otherwise `connect.port_unused`.
- *Interfaces.* A port block entry for an interface port matches all members; `i2c: { sda: x, _: nc }` matches
  members individually.
- `connect.unconnected` (a warning today) is removed; the error `connect.unmatched` replaces it.
- *Patches and transforms.* `connect.unmatched` is checked on the module's own statements *before* its
  transforms; ports of instances that a transform creates or rewires are checked on the transform's output
  and reported at the transform (`transform.unmatched`). A port left open by `override disconnect(a, b)` is
  reported as `override.disconnect` (prominent, at the override), not as `connect.unmatched`.
- *`nc` lives in the circuit.* A port is marked unconnected only in the circuit (`= nc`, `_: nc`); the
  schematic draws the no-connect marker from that. There is no `nc` style for labels in `x.sch.zap`.
- *Pin assignment.* A pin chosen by `assign` (@meaningsem) counts as connected.

=== Scoped defaults and transformers: `default` and `transform` <nextrules>

Two mechanisms, taken from Typst's `set` and `show`: *scoped defaults* that every matching instance in a scope
and below starts from, and *transformation* of the elaborated output of a subtree. Both are patches in the
sense of @patches, which defines their selectors, their order against arguments and overrides, and their
errors. Typst's words do not fit Zap: `set` reads like assignment, while the statement supplies soft start
values; `show` reads like display, while in Zap it rewrites circuit and geometry, and "show" collides with the
many views that do show things.

#table(
  columns: (auto, 1fr, 1fr),
  [Pair], [For], [Against],
  [`set` / `show`], [Familiar to Typst users; short.], [Both words mislead here (above); `show` next to
    schematic and board "views" is confusing in conversation and in the UI.],
  [`default` / `transform`], [Says what happens: a default, a transform. `transform` is already the concept's
    name in @transform and the UI's ("changed by `Hardened`"). Neither collides with `override` (one path),
    `prefer` (a soft bound), `where` (selection) or `for` (purpose).], [`default` is also the word for a
    parameter's default value (`n: Int = 4`); `transform` is long. Both are acceptable: a `default` statement
    is exactly a default for many instances.],
  [`each` / `rewrite`], [Short; `each Resistor(..)` reads well.], [`each` sounds like a loop (code mode has
    `for`); `rewrite` suggests text rewriting, which @transform excludes (no syntax macros).],
  [`given` / `apply`], [Neutral words.], [Vague; `apply` is already the MCP tool and the operation verb
    (@sessions).],
)

#decision[`default`, `transform` and `title`][Decided (was open decision G). `set` is renamed `default`;
`show` becomes `transform`; multilingual labels use `title` (@nexttext). The keywords say what they do and
line up with `override` (one path, replaces): `default` supplies soft start values for many instances,
`override` patches one path, `transform` rewrites a selection or a whole subtree after elaboration.]

```zap
module Board() {
  default Resistor(package: Chip(I0402), tolerance: <= 1%)      // every Resistor below starts from this
  default Capacitor(dielectric: X7R | C0G)

  transform Capacitor where v_rated < 2 * v_applied: (c) => c with { v_rated: >= 2 * v_applied }
  transform instances where has_port(Power): (ic) => { ic; decouple(ic) }
  transform all: hardened                                         // the whole subtree through a transformer

  let psu = Psu()
  let rf  = RfFront()
}
```

- `default M(args)` supplies a start value for every parameter of `M` that an instance of `M` in the scope and
  below does not receive by argument or override. A caller's argument always beats it, an outer scope's
  `default` beats an inner one, and it never narrows: an instance may pass `tolerance: <= 5%` under
  `default Resistor(tolerance: <= 1%)`. The value carries origin *Default* (@intent). Full order: @patches.
- `transform Selector: f`, where `f` is a function value, replaces every match in the elaborated subtree of
  the scope by the function's result. `transform all: f` passes the whole fragment of the scope through `f`:
  the *output transformer* of the request. Both follow the rules of @transform: pure, checked after,
  provenance recorded, `sealed` respected. The wrapping-component form of @transform stays as the way to
  write a reusable transformer (`hardened` above is such a function).
- *Order.* Transforms run on the produced output: inner scope first, then outer; among the transforms of one
  scope in source order (@patches). This is the one place where statement order matters, and it is an
  explicit chain in the sense of @core ("Where order is meaning, it is written as one explicit chain"): the
  formatter keeps the `transform` statements of a scope together, and a lint reports two transforms of one
  scope whose matches overlap.
- *Write-back.* Objects created or changed by a transform are read-only in the UI with derived paths
  (`psu.u1#decouple.c[vdd]`), like array elements: the UI offers "change the rule" or "override at this path".
- *Where it applies.* A module's own transforms apply to its own content. A context (@contextsem) may bring
  transforms for a whole build (assembly-house part numbers, a fiducial style) as patches on its root; this
  replaces the "a build is a wrapper component that transforms" text of @build.

#decision[Transforms in language 0.4][Closes the question of `show` rules (decision G of @decided). Order and
selectors as in @patches; contexts may carry them as patches on the root.]

=== Multilingual text and labels <nexttext>

Every technical object gets a readable label, in several languages from the start, and user-named things
(nets, ports, modules) can have labels per language too. The identifier stays the path; a label is
presentation. The keyword is `title`, because `label` already names the schematic's net labels (`label(v3, style:
power)`, @nextteleport).

```zap
use std::i18n::{Text, tr}

port en: Net is Input title "Enable"                         // a literal in the project's source language
port en: Net title tr("pin.enable")                          // a key into the translation tables
port en: Net title text("Enable", zh: "使能", de: "Freigabe")   // inline translations
port en: Net title tr("pin.enable", zh: "使能")               // a key with an inline translation
module Psu() title text("Power supply", zh: "电源") { }

translations Zh: zh for project {
  "Enable" = "使能"                                          // by source text (gettext style)
  pin.enable = "使能"                                         // by key
}
```

- *Type.* `Text` is one std struct: `Text { key: Option<Path>, source: String, inline: {Lang: String} }`: a
  key into the translation tables (optional), the text in the project's source language (`[i18n] source =
  "en"` in `zap.toml`; for a key without source text, the source language's table entry), and inline
  translations. A plain string literal where `Text` is expected is `Text { key: None, source: "..", inline:
  {} }`; `tr(key, ..)` and `text(source, ..)` build the other forms, inline translations as named arguments
  per language. `|` stays the union operator only. `String` stays for identifiers built in code mode, file
  names and messages; `Text` is for anything shown to a person.
- *Lookup.* For language `L`: the inline translation, else the translation modules in scope (project first,
  then packages, then std), by key or by source text, else the source text, marked untranslated
  in the UI. Deterministic: the order of translation modules is the import order, and two entries for the same
  key in one module are an error.
- *Translation modules* are modules of kind `translations` with a target language and a subject (`translations Zh: zh for std`; `for std`,
  `for project`, `for pkg("ti/tps62130")`). std ships `en` and `zh` for its vocabulary: meanings, field names,
  units, interface members, std module and pin labels, finding messages. Custom translation modules are imported
  like anything else.
- *Standard vocabulary.* std declares the labels of fields once (`field voltage: Voltage title
  tr("field.voltage")`), so every net's voltage is "Voltage / 电压" without the user doing anything. A user label
  may link to the vocabulary by key instead of a literal; a lint suggests the key when a literal equals a
  vocabulary source text.
- *Output.* Schematic, silkscreen text, BOM headers, docs and the inspector render labels in the language of
  the context (`language: zh` in the context, or the editor's UI language for screen views). Net names on the board and
  in fab files stay identifiers (ASCII), because fabs and CAM tools expect them.

#decision[Translations as Zap modules, UI chrome as Fluent][Design vocabulary (std, packages, user labels)
lives in Zap translation modules, so it is versioned, reviewed and packaged like design data. The editor's own
strings (menus, dialogs) are Fluent files (`fluent-rs`, Apache-2.0/MIT) in `zap-ui`, because they ship with
the binary and do not depend on a project. One key namespace joins them where the inspector shows both. Keys
are recommended for std and packages, source text for project labels.]

=== Affinity rethought <nextaffinity>

A connection joins nets; an affinity joins *placeables*: pads, parts, submodules, nets' copper, regions. It
says "should be close" or, new, "should be apart", with a hard bound and a preference, like any field
(@intent). Spec 0.3 wrote it with `~` (`affinity a ~ b`), which reads like a connection; language 0.4 names
the relation. Affinities are the placement view of the one relation vocabulary (@relations): the same `near`,
`apart`, `align`, `compact` and `loop` facts also drive sketches, routing and the schematic, chosen by the kind
of their subjects.

```zap
near(c_vdd.a, u1.vdd, max: 3mm, prefer: lower)                 // pad to pin
near(psu, mcu, prefer: lower)                                   // submodule to part: region distance
apart(psu.sw, adc, min: 15mm, prefer: higher)                   // negative affinity: keep away
apart(Noisy, Sensitive, min: 5mm)                               // by meaning: every pair of such nets' parts
compact(psu, prefer: lower)                                     // keep a submodule's parts together (area)
loop(c.a, u1.vdd, u1.gnd, c.b, prefer: lower)                   // current loop area
align(led, shape: row)                                          // a soft arrangement (row, column, circle)
```

#table(
  columns: (auto, 1fr, 1fr),
  [Relation], [Measures], [Ends],
  [`near(a, b)`], [Distance of the nearest two pads (pads, pins), or of the two regions (parts: courtyards;
    submodules: union of their parts' courtyards).], [pad, pin, port, part, submodule, net (its copper),
    region],
  [`apart(a, b)`], [The same distance, with a lower bound; preference usually `higher`.], [as `near`, plus
    meanings (all pairs)],
  [`compact(m)`], [Area of the convex hull of `m`'s parts.], [submodule],
  [`loop(p1, ..)`], [Area of the polygon through the pads.], [pins (three or more)],
  [`align(xs): shape`], [Deviation from a row, column, circle or grid.], [parts, collections],
)

- Purposes imply affinities as today (`Decoupling(of)` implies `near` and `loop`); meanings may imply
  `apart` (`meaning Noisy { apart(self, Sensitive, min: 3mm) }`), and module kinds may imply `compact` (a
  submodule is placed as a group unless the design says otherwise).
- *Readers.* Placement (a solver port) turns hard bounds into constraints and preferences into
  weighted objectives; group placement places a `compact` submodule as one rigid group first and refines inside.
  DRC reports violated hard bounds (`layout.affinity`), with a score per affinity. The board view draws `near`
  as lines coloured by score and `apart` as a dashed red line only when violated. The schematic uses `near`
  between parts to place them next to each other.
- *What it replaces.* `affinity a ~ b` (removed; written `near(a, b)`), and the implicit "a block is
  placed together" behaviour of the placer, which becomes an explicit default `compact`.

#decision[Named relations, apart as its own relation][A negative weight would make "close" and "far" the same
statement with a sign, and the solver's preference shapes (@intent) are monotone per relation. `apart` with a
lower bound is clearer in text, in the UI (a different glyph) and in the solver.]

=== Nets do not teleport <nextteleport>

The language already has no global names (@core): `GND` connects to nothing by its name. The schematic must
show this too. Rule for every schematic drawing, by hand or arranged:

- A net drawn in two or more pieces that no wire joins shows a *label* on every piece, and a label is always
  attached to a wire or a pin (never floating). A connection that is not visible as a wire is visible as two
  labels with the same text, and nothing else connects.
- A net's name appears in the schematic only through a label. Typing a name on a label is either a *rename*
  of that net (when the label is the net's only name) or an explicit *join*: the UI asks, and a join writes a
  `connect` statement that the diff shows. There is no hidden connection by equal text anywhere on a
  module's canvas; power and ground symbols are labels with a style.
- A label whose text equals another net's name in the same scope without being joined is the warning
  `sch.label_ambiguous`. There are no pages and no off-page tags; page cross-references exist only in
  documents (`zap-doc`).

This makes `label(..)` in `.sch.zap` a pure style call (how the label looks) and moves
the decision "which pieces get a label" into the arranger, where it is a rule instead of an option.

=== Patterns: grids, axes, construction lines, clipping, offsets <nextpatterns>

#note[Part of geometry values][Patterns are geometry values (@geomvalue) and are built by the
same crate. This section describes the pattern operators; the value types are in @corerebuild.]

Repetition along geometry is frequent (via stitching, LED matrices, test-pad fields, thermal via arrays,
antenna arrays, mounting-hole circles) and today needs a `gen` block with arithmetic. Patterns are std
functions that produce *lattice-keyed collections*, so paths stay stable when the pattern is clipped or grows.

```zap
sketch {
  let spine = construction(polyline([(0mm, 0mm), (20mm, 5mm), (40mm, 0mm)]))
  let g  = grid(pitch: (1.2mm, 1.2mm), extent: board.outline)              // a lattice, not yet clipped
  let a  = product(along(spine, pitch: 2mm), axis(n: 3, pitch: 1mm, dir: 90deg))   // two axes
  let p  = polar(center: origin, d: 16mm, n: 6)
  let ck = alternate(g, [A, B])                                            // checkerboard over the lattice
  let keep = board.outline.offset(-0.5mm) - (zone_rf.area.offset(1mm))     // area minus expanded area
}

let pts = g.clip(keep)                                              // phase 1: stated outline and zones
let stitch: {keys(pts): Via} = Via() { p: gnd }                     // one element per point, keyed (i, j)
place(stitch, at: pts)                                              // element-wise (@broadcast)
let leds: {keys(matrix): Led} = Led()                               // matrix = grid(pitch: 5mm, n: (8, 8))
place(leds, at: matrix)
let ring = outline(board.outline, width: 1mm)                       // a band: offset minus the shape
```

- *Instances at pattern points.* A collection declared with the pattern's keys (`{keys(p): T}`) has one
  element per point; `place(x, at: p)` puts each element on its point by the broadcasting rule
  (@broadcast; `index` is the key in the initializer). The instance collection belongs to the circuit, the
  `place` call to `x.pcb.zap` (@facets04). It replaces `gen` loops that create and place instances on a
  grid, and the draft form `init over pattern`, which is removed.
- *Lattice keys.* Keyed collections accept tuple keys of integers, `{Lattice: T}` with `Lattice = (Int,
  Int)` (spec: `{(Int, Int): T}`). The keys come from lattice coordinates, not from a counter, so clipping
  away an element or extending the grid touches only those keys (@core, keyed collections). An element at
  `(3, -1)` is `stitch[(3, -1)]`.
- *Operators.* `grid`, `axis`, `along(curve, pitch | n)`, the product `product(p, q)` of two patterns, `polar`,
  `alternate(pattern, [variants])` (a key-dependent choice: an enum value per element, e.g. two via sizes or
  rotated LEDs), `clip(pattern, area)` (keeps elements whose anchor is inside; area arithmetic by `zap-poly`),
  `offset(shape, d)`, `outline(shape, width)` (shape offset minus shape), and the set operations `+`, `-`, `&`
  on areas.
- *Where they work.* In sketches (construction geometry, @sketch), in footprints (pad arrays of packages), in
  layouts (instances at pattern points), in symbols, and in 3D (patterns on a plane of a body).
- *Component level.* A collection of modules (`{keys(p): Stage}`) replicates a module with its layout; `place(stage, at:
  p)` puts each copy, and overrides address single elements as usual. `place(stage, at: (20mm, 0mm), mirror: y)` puts a
  *mirrored copy* on the same side of the board: child poses, tracks, vias, zones and areas are mirrored, packages
  keep their shape and only change position and rotation. Where a package is not symmetric, a track end follows its
  pin and `layout.mirror_pad` reports the copper that no longer meets the pad (spec 12.7). `mirror: [None, y, None, y]`
  mirrors every second copy of a row.
- *Only in one region.* `pattern.clip(area)` keeps the points inside any area value, e.g. `board_area & window`;
  the other points keep their keys.
- *What it replaces.* `gen` loops for regular geometry, and the `pattern` constraint of the sketcher for
  instance arrays (the constraint stays for sketch entities).

#risk[Clipping and stable keys][A pattern that is clipped by an area that depends on solved geometry (phase 4)
cannot decide which instances exist (phase 1). Rule: the clipping area of an instance pattern must be phase 1
(stated outline, stated zones); copper patterns (constructed vias in a zone) may clip by phase-4 areas
because they create constructed copper, not instances. The type checker enforces it with `phase.too_late`.]

=== What changes in the frozen chapter

@core is amended at four points, all in language 0.4 (before 1.0, so without a compatibility path, @next10):

#table(
  columns: (auto, 1fr, 1fr),
  [Point], [Was], [Becomes],
  [Connecting], [`a ~ b` states that two things are the same net.], [`connect a, b` (and net bodies, port
    blocks) state it. Same semantics, new spelling. An unconnected port must be `nc` (exhaustive), no longer
    "or a finding".],
  [Kernel], [Components, ports, fragments; many statements.], [Modules with the kernel kinds `module` and
    `component`; a small grammar whose other statements are std calls producing facts (@corerebuild).],
  [Numbers], [Quantities are outward-rounded floats.], [Values derived from literals by exact operations stay
    exact rationals; only real arithmetic gives outward-rounded intervals (@corerebuild).],
  [Designators], [A derived label.], [A derived label *per context and scope*, rendered, with pins
    (@nextctx). Still never identity.],
)

No other frozen decision changes. Unordered declarations hold (the sections are formatting; transform order is
an explicit chain). Path identity holds (lattice keys are keys; transform-created objects get derived paths).

=== Compatibility: none before 1.0, editions from 1.0 <next10>

Zap is at version 0.x until 1.0 is declared. The policy:

- *Before 1.0* every language version (0.3, 0.4, 0.5, ..) may break anything. There are no editions, no
  deprecated forms, no warnings that point from old to new spelling, and no migration command for users. A
  change rewrites our own repository (corpus, std, examples, tests) once, with a throwaway script, in the
  package that makes the change; the old form is deleted from spec and code in the same package.
- *From 1.0* the rules of @core "Versioning" apply: a project names its edition, the compiler supports old
  editions, `zap fix` migrates between them, syntax and defaults change only at editions, the IR and lock
  formats carry versions and migrate forward, packages follow semantic versions.
- This plan is language *0.4*. It replaces 0.3 completely.

== Contexts and designators <nextctx>

=== The problem

Reference designators (`R1`, `U3`) are printed on the board, used in the BOM, the placement file, the
assembly drawing and every conversation with a factory. Zap treats them as a derived label of the path and
records them in `zap.lock` (@production). That is right, but it assumes one numbering per project. Real
cases break that assumption:

- A module viewed on its own (a reusable `Psu`) has no numbering, or a different one than inside a board.
- A module used eight times (`ch[0..8]`) has eight numberings of the same insides.
- A panel with two different boards has two `R1` printed on the copper, but the assembly house needs one
  unique designator per placement in the panel's BOM and placement file.
- The same board built by two factories, or in two runs, may need different assembly designators while the
  printed ones are fixed by the released copper.

So a designator is not a property of an instance. It is a *rendering* of an instance in a *scope*, for a
*role*, in a *context*.

=== Contexts are values <contextsem>

A *context* is a value of the std struct `std::build::Context`. The declaration form is sugar:
`context C extends P { k: v, ..; patches }` is a constant built as `P with { k: v, .. }` (struct update) plus `P`'s patch list followed by the patches written in the body (@patches). A context has no
ports, no facets and no instances of its own. It does exactly three things:

#table(
  columns: (auto, 1fr, 1fr),
  [Job], [Written], [Effect],
  [Choose the root], [`root: Main(edition: Pro)` (a module instance expression) plus `override`,
    `default` and `transform` statements in the body, which are patches on the root.], [The design that is
    built: the root module with its arguments, patched.],
  [Fit parts], [`override bar.led { fitted: false }`, `override instances where is Debug { fitted: false
    }`.], [Marks components fitted or not fitted (@notfitted).],
  [Production settings], [The other fields of `Context`.], [Fab, assemblers, stock, quantities, designator
    scopes and everything else a build needs that is not the design.],
)

```zap
context Default {                                  // the project's base context (zap.toml: default_context)
  root: Main()                                     // the entry point
  designators: Designators {
    print: scope(of: board, policy: path_order),   // what the silkscreen, schematic and docs show
    assembly: same_as(print),                      // what BOM and placement files use
  }
}

context Proto extends Default {
  target: JlcpcbStandard2L
  quantity: 10
  stages: [fab(Jlcpcb), smt(Jlcpcb, side: top), hand(InHouse, parts: [j_usb, bar.led])]   // @nextprod
}

context Series extends Proto {
  root: Main(edition: Pro)                         // `edition` is an ordinary parameter of `Main`
  quantity: 1000 | 5000
  base: release("v2.3")                            // change class against a release (@change)
  override r_sda { value: 2.2kΩ ± 1% }             // a value variant: a patch on the root
  override bar.led[3] { fitted: false }            // a fitting variant
}

context SeriesPanel extends Series {
  root: Panel(of: [Main(edition: Pro), SensorTag()], array: (2, 3))
  designators: Designators {
    print: scope(of: board, policy: locked),        // the copper is released; never renumber
    assembly: scope(of: panel, policy: prefix_board("{board}{copy}-{print}")),   // A1-R1, B2-R1, ..
  }
}
```

- *Fields of `Context`.* `root`, `target` (fab profile), `stages` (fab, assemblers, hand work, @nextprod),
  `quantity`, `libraries` and stock (@nextlibs), `selection` (sourcing policy), `designators` (scopes and
  policies), `language` (of production outputs and documents), `base` and `allow` (the change class against
  a release, @change), and the build environment inputs that make a build reproducible. An unknown field is
  `type.unknown_field`. `zap.toml` holds none of these (@zaptoml).
- *Variants.* A product variant *is* a context; there is no `variant` keyword. A root may take ordinary
  parameters (`Main(edition: Pro)`, declared in `Main`'s header); they are parameters, not a variant
  mechanism. Value and fitting differences are patches in the context body.
- *Inheritance.* `extends` is struct update: the child's fields replace the parent's field of the same name
  as whole values (a child that wants to change one role of `designators` writes `designators:
  parent.designators with { assembly: .. }`). The parent's patches apply first, the child's after them, so
  the child's win (@patches). No multiple inheritance.
- *Paths.* The root instance has the empty path; every path in a context and in the lock is relative to it
  (`j_usb`, `bar.led[0]`, never `main.j_usb`). In a panel root, the boards are `board[k]` with `k` the key
  of the panel's array (`board[(0, 1)].r_cc1`).
- *Campaigns.* A campaign (several builds ordered together) is not a context: it is a separate std value,
  `let spring = campaign([Proto, Series])`, which `zap quote` and `zap export` accept. The `build` keyword of
  the earlier draft is not introduced; the `build` of @build is a context with a target and a quantity.
- *Scenarios and run-time modes* are not in 0.4: checks run per context. Sweeps over operating conditions
  are `test` parameters (@prosim).
- *Selection.* `zap build|check|export --context Proto`; without it `default_context` from `zap.toml`; without
  that an implicit context with `root: Main`, the project's target and the default designator policy. The
  editor has a context selector in the status bar; every view renders in the selected context.
- *Viewing a submodule in a context.* Opening `Psu` in the editor while the context is `Series` shows `Psu` as
  it appears in that build. If `Psu` occurs more than once in the root, an *instance selector* next to the
  context selector picks the occurrence (`psu`, `aux.psu`), as Altium does with channel tabs; the default is
  the first in path order. Without any occurrence (a library module), the module is its own root in an
  implicit context. Designators that the lock does not pin for the module are provisional there, and drawn in italics on
  the sheet and on the silkscreen.

==== Not fitted <notfitted>

A component marked not fitted stays part of the design; only its manufacture and
its electrical effect go away:

#table(
  columns: (auto, 1fr),
  [Aspect], [A not-fitted component],
  [Netlist], [Stays: its pads stay on their nets; net names do not change.],
  [Copper and layout], [No change: footprint, pads, courtyard and routes stay; DRC checks them.],
  [Electrical checks], [Its ports stay connected, but it provides nothing, loads nothing and satisfies no
    obligation or purpose (an omitted pull-up is an ERC finding of the context that omits it).],
  [BOM, placement file, assembly stages], [Absent.],
  [Designator], [Kept (not reused); the schematic and the assembly drawing mark it DNP.],
  [Simulation], [Its model is removed (open between its pins).],
  [Sourcing and quotes], [Not selected, not priced.],
)

Un-fitting a submodule un-fits every component inside it. Fitting is a patch, so the last patch on a path
wins in the order of @patches; a `fitted: false` on a non-component that contains no component is
`patch.no_target`.

=== Designators are rendered per scope and role

```
designator(context, role, instance) = policy(role)(scope(role, instance), pins, lock)
```

- *Role.* `print` (schematic, silkscreen, assembly drawing, documentation) and `assembly` (BOM, placement
  file, factory-facing lists). Most contexts set `assembly: same_as(print)`. More roles are possible (a test
  fixture's numbering) but not planned.
- *Scope.* A subtree in which designators are unique: `root`, `board` (each board instance; the default for
  print), `panel`, `module(M)` (each instance of `M` numbers its own insides, the classic per-channel
  numbering), or `each X` for every instance of a kind.
- *Policy.* How numbers are given inside a scope: `path_order` (default: per prefix, in path order),
  `position` (top to bottom, left to right on the board, side by side, as assembly houses like it), `locked`
  (only what the lock records; a missing entry is an error, for released copper), `prefix_board(format)` and
  `hundreds(module)` (channel 3's `R5` becomes `R305`), and a code-mode function for anything else.
- *Designator assignments.* A module may fix designators of its own insides: `designate(r_fb, "R1")`. An
  assignment applies only when the scope in force is that module's scope (`module(M)` or `M` as root); in a
  larger scope it is ignored and the inspector says so. A context may assign anything in its scopes
  (`designate(main.u1, "U1", role: print)`); two assignments of the same text in one scope are an error.
- *Stability.* Designators are a live solver (@runclass) pinned under their subject, the scope (@pinscope):
  print designators of a board subject are shared by every context with the same inputs, like its copper, and
  `policy: locked` reads the entry of the context named by `base`, or of any context with the same board
  subject. Relocking keeps every recorded designator whose instance still exists with the same prefix, new instances
  get numbers after the highest ever recorded, removed numbers are not reused, `moved` carries designators
  along. A context without a designator pin file (a scratch context, a library module) renders the policy fresh and
  marks the result provisional.
- *Mapping.* When `print` and `assembly` differ, `zap export` writes a cross-reference
  (`out/<context>/designators.csv`: path, board, copy, print, assembly), the assembly drawing shows the
  assembly designator next to the print one, and the inspector shows both.

```toml
# zap.lock/designators/Main.print.toml: the numbers of the board, for whoever builds it
[[pinned]]
used_by = ["SeriesPanel:board[(0, 0)]", "SeriesPanel:board[(0, 1)]"]
[pinned.high]
"R" = 1
"U" = 2
[pinned.items]
"ldo.u" = { asked = "U", result = "U2" }
"r_cc1" = { asked = "R", result = "R1" }

# zap.lock/designators/Panel.assembly.marks.toml: with them `A1-U2` is computed, not stored
[pinned.items]
"board[(0, 0)]" = { asked = "Main", result = "A1" }
```

=== Panels with two designs

Panel children are board instances keyed by lattice position, so a copy is `panel.board[(i, j)]` in the lock
and in paths. In `prefix_board("{board}{copy}-{print}")`, `{board}` is the letter of the distinct board module
in order of first appearance (`A` for `Main`, `B` for `SensorTag`) and `{copy}` the 1-based index of that
board's copies in row-major lattice order. A stated `array: (2, 3)` is source; an automatic `array: fit(..)` is
the panel-layout solver's pinned result (@runclass).

The worked case: `SeriesPanel` holds three copies of `Main` and three of `SensorTag`. Both boards print `R1`.
Print scope is `board` (each board instance) with `locked` policy, so the copper of each board is the released copper. The
assembly scope is the panel, with `prefix_board`: each placement gets `A1-R1`, `A2-R1`, `B1-R1`, ..; the BOM
groups by part as usual and lists these designators; the placement file has one line per placement in panel
coordinates. The cross-reference lets an operator find `B2-R1` on the panel as "`R1` on the second
`SensorTag`". If the assembly house panelizes itself (JLCPCB's own panel), the context has no `Panel` root and
assembly equals print.

#decision[Designators are a view of a scope, with assignments and a pinned result per scope][Rejected: storing designators
in source next to instances (they would be identity in disguise and conflict between contexts), and one global
numbering in the lock (cannot express panels or channels). Recommended defaults: print scope `board`, policy
`path_order`, assembly `same_as(print)`, so a simple project never sees this machinery.]

#risk[A second meaning of "designator" in conversations][Two numbers for one part (print, assembly) confuse
people. The UI always shows the print designator first and the assembly designator only in assembly views and
on hover, and `zap export` refuses an assembly role that is not unique in its scope (`designator.duplicate`).]

*Crates* (0.4 names, @crates2). The context and its evaluation: `zap-lang` (a context elaborates to a
`Context` value: root expression, target, stages, scopes, rules). Designator policies and the pin files:
`zap-build`, with the policies as plain functions in a module `designate`; the views (`zap-view`) only receive
the rendered map. The selector: the protocol (context and instance in the view subscription), the editor
session (one compiled state per selected context, cached), `zap-ui`. CLI: `--context`.

== Production stages, quotes and layered libraries <nextprod>

Today a build has one target and one assembly house, and `zap supply price` prices the lock for N boards.
Real orders are split: bare boards from one fab, SMT assembly by another house, three connectors soldered by
hand, some parts consigned from the own shelf. Each step has its own stock, MOQs, prices and quote. The
request asks for quotes of whole panels or boards with or without assembly, by custom rules or by a provider's
pricing ("JLCPCB quoting", "PCBWay quoting"), as ranges, always for a quantity.

=== Stages of production

```zap
context Proto extends Default {
  quantity: 10 | 50 | 200                        // always required; several give a quote per quantity
  stages: [
    fab(Jlcpcb, target: JlcpcbStandard2L, panel: provider),      // bare boards; the provider panelizes
    smt(Jlcpcb, side: top, parts: all - hand_parts, stock: provider),
    hand(InHouse, parts: hand_parts, stock: layers([shelf("lab-berlin")]), per_joint: 0.15EUR),
  ]
  let hand_parts = [j_usb, bar.led[*], j_uart]
}
```

- A *stage* is a value of a std enum: `fab`, `smt`, `tht`, `hand`, `test`, `ship`, each with a provider, the
  parts it handles (a selection over the root's instances; every fitted part must be handled by exactly one
  assembly stage, else `stage.unassigned` or `stage.double`; not-fitted instances need none, @notfitted; in
  a panel `hand(.., parts: [board[*].j_uart])` covers all copies, and selections may use `instances of T
  where ..`), the stock it draws from (`provider`, `consigned`, or named layers of the context's supply
  stack such as `[jlcpcb_private, jlcpcb]` or `shelf(..)`, @nextlibs) and provider options. Stage order is
  the list order; a stage may need another's output (`smt` needs `fab`).
- Assembly outputs are per stage: `zap export --context Proto` writes `out/Proto/smt/{bom,cpl}.csv` with only
  the parts of that stage, and a hand-assembly sheet (`out/Proto/hand/sheet.pdf`) for the rest, with print
  designators and positions.
- *Quantities.* Selection runs once per context for its `plan_quantity` (default: the largest of `quantity`);
  quotes are computed per quantity for that one selection. A context that wants a different BOM per quantity is
  two contexts. A campaign (`campaign([Proto, Series])`, @contextsem) runs selection once over the union of its
  contexts' demand.
- Sourcing runs per stage: a stage with `stock: provider` sees only that provider's offers; `consigned`
  parts are bought anywhere and shipped to the provider (a shipping line in the quote); `shelf` parts cost
  nothing up to the shelf quantity.

=== Quotes

A quote is a solver result in the explicit run class (@runclass): pure, pinned in the lock with the hash of its
inputs, stale when they change.

```
quote(context, quantity) -> Quote {
  total: Range<Money>,                                    // a range, never a single number
  per_board: Range<Money>,
  lines: [QuoteLine { stage, item, qty, ordered_qty (MOQ, multiples), unit: Range<Money>, source, rule }],
  assumptions: [Text], unverified: [Text], valid_until: Date,
}
```

- *Ranges.* A price table read from a provider's website has uncertainty (rounding, undocumented surcharges,
  exchange rates); a rule may state a range (`per_joint: 0.0017USD .. 0.0025USD`). Totals are interval sums.
  Live API quotes, where a provider offers them, give a point inside the range and narrow it.
- *Quantities and MOQ.* `quantity` is required (`quote.no_quantity`). Every line records the quantity used
  and the quantity ordered after MOQ, reel and multiple rules; the leftover is listed.
- *Provider port.* `trait QuoteProvider { fn quote(&self, req: &QuoteRequest, data: &QuoteData) ->
  QuoteLines }` in `zap-solvers` (0.3: `zap-supply`), pure: the request is the stage with its board facts (size, layers, finish,
  copper weight, holes, panel, sides, joint counts, unique parts, part lines) and the data is a dated snapshot
  (price tables, offers). Adapters: `Rules` (a quote written in Zap, below), `Jlcpcb` and `Pcbway` (their
  published pricing as rules plus offers from the supply snapshot), and later live adapters that fetch a quote
  through an API into the snapshot (I/O stays in `zap-cli`/`zap-server`, as for supply).
- *Rules in Zap.* A provider's pricing is an ordinary module of rules, so a company can write its EMS
  partner's contract:

```zap
quote EmsBerlin for smt {
  setup: 180EUR
  per_unique_part: 2.5EUR
  per_joint: 0.012EUR .. 0.018EUR
  stencil: if sides == 1 then 45EUR else 80EUR
  minimum: 250EUR
}
```

- *Reading quotes.* `zap quote --context Proto` prints the table per quantity; the editor shows a quote panel
  with the breakdown and what makes it expensive (the advice of @solverport applied to quotes: "the 0.2 mm via
  moves the fab into a higher class"). Quotes of a whole panel or a single board with or without assembly are
  contexts with different stages, compared side by side.

#decision[Quotes are an explicit solver behind a provider port, always for a quantity, as ranges][Pricing knowledge is
data (rules and snapshots), so it can be reviewed, versioned and kept deterministic. Rejected: calling provider
web APIs during a build (not pure, not reproducible); single-number quotes (they claim a precision the inputs
do not have).]

#risk[Published pricing drifts][Provider price tables change without notice. Each adapter's rules carry the
date and source they were read from, quotes older than the snapshot's validity are stale, and the quote report
lists every rule marked unverified (the same practice as the fab profiles).]

=== Layered part libraries <nextlibs>

A context has two ordered stacks. `libraries:` resolves *definitions* (components, packages, symbols, models):
`project`, imported parts (`package("kicad")`, @prolibs), dependencies, `generic`. `supply:` resolves *offers and stock*:
`shelf(..)`, `jlcpcb_private(..)`, `jlcpcb`, `distributors(..)`, ERP adapters. In each stack a part is looked
up from the top; an offer from a higher supply layer shadows the same part's offer from a lower one (a private
price beats the public one), and a layer may add parts that the lower ones do not know. A stage draws stock from
named supply layers; targets carry no stock.

```zap
context Proto extends Default {
  libraries: [
    project,                                   // lib/ of the project: curated parts, own data
    generic,                                   // std families (resistors, capacitors) as open requirements
  ]
  supply: [
    shelf("lab-berlin"),                       // inventory CSV: what is on hand
    jlcpcb_private("account-main"),            // parts bought into the JLCPCB account, private prices and stock
    jlcpcb,                                    // JLCPCB/LCSC public library: basic and extended
    distributors([Lcsc, Mouser, DigiKey]),
  ]
}
```

- Each supply layer is a supply adapter with a snapshot file under `supply/<layer>/<date>.json`. The
  selection solver sees one merged offer list in which every offer carries its layer; the explanation of a
  choice names the layer ("private library: 0.0021 USD, 4 000 in stock").
- *JLCPCB private library.* Parts a customer pre-orders into the JLCPCB account (private stock, their own
  price, no extended-part fee where JLCPCB waives it). Import path: the account's parts list exported as CSV
  from the JLCPCB website, read by an adapter into the layer's snapshot. Whether JLCPCB offers an API for it is
  unverified; the CSV path works without one. Fee rules per layer go into the provider's quote rules.
- Definition layers scope *data*: a project part overrides a package's definition of the same part
  number (with a lint when they disagree on pins).

*Crates* (0.4 names, @crates2). `zap-solvers` (stages, quote port, rules adapter, layered merge, layer tags on
offers), `zap-build` (per-stage export), `zap-lang` (`quote X for stage { .. }` is a module of kind `quote`),
the `zap` application (`zap quote`, snapshot fetching), `zap-ui` (quote panel).

== Project, files and sessions <nextproject>

=== The file system is a peer <nextfs>

The rule is symmetric: *the file system is a participant like a person* (`disk`, @participants). Whatever
the UI changes is on disk at once; whatever changes on disk is in the UI at once; when both change the same
file, the changes are merged on the syntax tree (@mergemodel), not overwritten.

#table(
  columns: (auto, 1fr),
  [Direction], [Behaviour],
  [UI to disk], [Every committed transaction (an operation, a finished drag, typing once the edited statement
    parses, else after 2 s idle) is written to its files at once, atomically (temporary file, rename). A
    transaction over several files is written as one group (temporary files, then renames in path order) that
    the watcher recognizes as one. There is no "save"; a Git commit is a separate act (@sessions). The server
    records the hash of what it wrote, so the watcher recognizes its own writes (exists).],
  [Disk to UI], [The watcher reads changed files after the directory is quiet (exists, 50 ms) and applies
    them as one transaction of `disk` per quiet window (or of an agent's worktree, @agentsession), so presence
    and history show "changed on disk". `zap batch begin|end` makes an agent's
    multi-file edit one transaction.],
  [Both at once], [A three-way merge on the syntax tree (@mergemodel): base is the text last agreed with disk,
    ours the session's, theirs the disk's. Independent statements merge; on the same property *the transaction
    committed first wins* and the other becomes a proposal of its author. Disk changes are stamped when the
    watcher settles. Nothing is lost and nothing waits. The window for such a conflict is only the writer's
    debounce plus the 50 ms quiet time.],
  [Disk text does not parse], [The disk text wins as text (error recovery parses what it can); semantic
    operations on that file are frozen, and the session's pending transactions on it become proposals that
    re-apply once it parses (@transactions).],
  [A drag in progress], [A drag is a preview on the server (@clientserver). When it ends, its operation is
    rebased on the latest state by statement key (@stmtkeys), like any concurrent transaction. If the dragged object was
    deleted on disk meanwhile, the drag is dropped with a notice.],
)

- *Agents edit files* in their own worktree (@agentsession): their changes are proposals of that agent, with
  its rights. A process that writes the main working tree directly acts as `disk` with the owner's rights.
- *The CLI attaches.* `zap` finds a running editor server of the project through `server.json`
  (address, pid, `version`, `protocol`; mode 0600, in the user's state directory; @security, @versions) and attaches as
  participant `cli`, so `zap check` answers from the warm build in milliseconds and shows the same findings as
  the UI. Without a server, or with another protocol, it compiles cold with a note. Only the lock owner writes
  `zap.lock` (@lockowner).
- *MCP stays an option* for agents without a shell and for structured operations (placing, routing), where
  text is unwieldy (@apisurface).
- *Formatting.* The server never reformats a file the disk changed; the formatter runs only on statements the
  UI writes. Otherwise an agent's edit would come back reformatted and its next text edit would miss.

#decision[Write through, merge on the tree][Rejected: a save button (agents and the UI diverge until someone
saves), "last writer wins" (loses a user's drag when an agent writes the same file) and "disk wins" (would let
any shell process beat a person). The merge machinery is the one `zap merge` needs anyway (@mergemodel,
@gitmerge).]

*Crates.* `zap-session` (write-through, base tracking, the tree merge shared with `zap merge`, conflict
proposals), `zap` (watcher, atomic writes, `server.json`, attaching).

*Built:* write-through, the watcher with `zap batch` (a hold ends by itself after ten minutes; before it reads, the
watcher makes a file of its own and waits until the system tells of it, so that no file of a batch comes after it), Git's moves
of `HEAD` as participant `git`, the tree merge, `server.json`, and `zap mcp` attaching through it. A write
never replaces a text the session has not seen: the server compares the file with what it expects first, and
otherwise takes the file in and merges. *Built:* `zap check`, `build`, `export`, `select` and `lock` attach as
`cli`. They build with their own options from the sources of the session, so they report what they report without one.
Files of `path` dependencies are followed too, and shown read only.

=== `zap edit --web`: the editor as a local web app

`zap edit` starts the editor server headless today, and the web client connects to it from wherever it is
served. The CLI should open the editor in the browser in one command:

```
$ zap edit --web
editor: http://127.0.0.1:7461/?t=…   (opened in the default browser)
agents: `zap agent start --name NAME`, or `zap mcp`; HTTP at http://127.0.0.1:7461/api, MCP at …/mcp
```

- `zap-server` serves the web client's assets (the `zap-web` bundle: wasm, loader, fonts) from the same
  address as the WebSocket, so there is one origin and no CORS. The assets are embedded in the release `zap`
  binary by its feature `embed-web` (the build script copies the output of `trunk build --release` and stops
  with that command if it is missing; an ordinary build needs no trunk); `--ui DIR` serves a development build.
- A one-time token in the URL is exchanged for a cookie (`HttpOnly`, `SameSite=Strict`, `Secure` behind
  HTTPS), so other local users and pages cannot drive the editor. The page then replaces its address by one
  without the token. The server always has an owner token too, random unless `--token` gives one; `zap mcp`
  and a second `zap edit --web`, which prints new links, read it from the project's state (mode 0600, @security).
- A request with the `Origin` of another page is refused, whatever cookie it carries, unless it carries the
  owner token itself. This holds for `zap edit` without `--web` as well.
- `--allow-host NAME` admits another host name, e.g. a Tailscale name, and prints a link for it. Behind a TLS
  proxy (`tailscale serve 7461`) the client uses `wss`. A proxy keeps `Host` or sends `X-Forwarded-Host`, and
  sends `X-Forwarded-Proto`; a path prefix that it strips works, because the client's URLs are relative and the
  cookie is bound to the directory of the link. `POST /api/login-links` with the owner token makes new links.
- The desktop program (`zap-desktop`) stays separate: same views, server in process, no browser.

=== Hosted editing in sandboxes: one compose setup <nexte2b>

For a server-hosted setup (a user without a local install, an agent platform, a demo), every session runs its
own editor server inside a sandbox: a Firecracker microVM created from a template, with the project's working
tree inside it. Edits happen there; agents work there; the browser reaches the sandbox's editor through a
gateway. The sandboxes run on two open projects:

- `e2b-minimal`: self-hosted E2B in one privileged container. E2B's
  orchestrator plus a small Go API that speaks the part of the E2B REST API the official SDKs use; SQLite or
  Postgres state; templates on disk or S3; pause and resume (also on timeout); sandbox ports reachable through
  its proxy on the API port, routed by the headers `E2b-Sandbox-Id` and `E2b-Sandbox-Port` or by the host
  `<port>-<id>.<domain>`. Not supported there: auto-resume on traffic, fork, snapshots, volumes.
- `e2b-rs`: an async Rust SDK that sends the same requests as the official SDKs:
  lifecycle (create with template, timeout, metadata, envs, network rules, `on_timeout: pause`; connect, which
  resumes; set timeout; kill; list), commands (run, spawn in the background, reattach), files (read, write,
  list, watch), PTY and the template builder (`Template::from_dockerfile`, `build`).

This makes the control service Rust: decision M is closed (no TypeScript).

```
                      browser (zap-web, served by the sandbox's zap edit)
                                   | https / wss   http://localhost:8080/s/<session>/
                                   v
  +-------------------- docker compose "zap-host" ------------------------------------------+
  | gateway (zap-control gateway)  :8080  -- auth, session lookup, resume, proxy (HTTP + WS)  |
  |        |  E2b-Sandbox-Id: <id>, E2b-Sandbox-Port: 7878                                    |
  |        v                                                                                 |
  | e2b (e2b-minimal, host network, privileged, /dev/kvm)  :3000  API + sandbox proxy         |
  |        |  Firecracker microVM per session, template "zap-editor":                         |
  |        |    zap edit --web --listen 0.0.0.0:7878 --token-stdin /home/user/repo           |
  |        ^                                                                                 |
  | zap-control (zap-control api)  :8081 internal -- e2b-rs: create, clone, spawn, keepalive,  |
  |        sessions in SQLite (volume zap-control), git push before pause                     |
  +------------------------------------------------------------------------------------------+
```

#table(
  columns: (auto, 1fr),
  [Service], [What it is],
  [`e2b`], [`e2b-minimal`, built from its repository (or its image). Unchanged compose settings: host network,
    `pid: host`, `cgroup: host`, privileged, `/:/host` (it installs kernel modules and keeps its state in
    `E2B_DATA_DIR=/var/lib/e2b` on the host). API and sandbox traffic on port 3000; `LISTEN_ADDR=127.0.0.1:3000`
    so only the host reaches it. `E2B_API_KEY` set from a compose secret when hosted. `COLD_BOOT=false`,
    `DEFAULT_MEMORY_MB=2048` for editor sandboxes; `SANDBOX_ALL_MEMORY_MAX` sized to the host.],
  [`zap-control`], [New Rust binary (`crates/app/zap-control`, `axum`, `e2b-rs`, `rusqlite`), subcommand
    `api`. Owns sessions: `POST /sessions {repo, ref}` creates a sandbox from `zap-editor` (metadata user,
    project; `on_timeout: pause`; outbound network only to the template's allowlist: Git and package hosts),
    fetches the repository itself and clones it in the sandbox from a bundle (the Git credential never enters
        the sandbox; commits come back as a bundle and are pushed to `zap/<session>` only),
    spawns `zap edit --web` in the background with a fresh session token, waits for its health check, and
    returns the session URL. Keeps sessions alive while the gateway reports traffic (`set_timeout`), pauses
    idle ones after a commit to `zap/<session>` (author: the session's human; co-authors from the journal) and
    a push, keeps open proposals in the project's state (@security, inside the paused VM), kills them
    after the retention. State in SQLite on the volume `zap-control`; Git credentials from compose secrets,
    used only by `zap-control`. Talks to `e2b` at
    `http://127.0.0.1:3000` (host network locally, so no special DNS).],
  [`gateway`], [The same binary, subcommand `gateway`, on port 8080. Path routing `/s/<session>/…` (no
    wildcard DNS needed locally; a host route `<session>.zap.example` when hosted). For each request: check
    auth, look up the sandbox, resume it through `zap-control` if it is paused (e2b-minimal does not resume on
    traffic), forward to `127.0.0.1:3000` with `E2b-Sandbox-Id` and `E2b-Sandbox-Port: 7878`, including
    WebSocket upgrades (e2b-minimal's proxy is a Go reverse proxy, which passes upgrades). It strips its own path prefix; `zap edit --web` serves the web client with relative URLs. Also
    serves the session list page.],
  [web editor], [No service of its own: the `zap` binary in the template embeds the `zap-web` bundle and
    serves it next to the WebSocket (`zap edit --web`), so editor and server are always the same version.],
  [`caddy`], [Only in the `hosted` profile: TLS for the public host name in front of the gateway.],
  [agents], [Inside the sandbox (a shell, the files, the classic `zap` commands, which attach to the running
    editor server; file edits in their own worktree, @agentsession) or outside through Zap's HTTP API and MCP
    behind the gateway with a token minted for them (@security). All are participants of the same session.
    Direct `e2b-rs` file access is for the operator, not for agents, because it would bypass rights.],
)

*Volumes and ports.* Host directory `/var/lib/e2b` (templates, snapshots, running sandboxes; `e2b`);
volume `zap-control` (session database, bare repositories); volume `zap-sessions` (working trees of the local backend,
below); secrets `git-token`, `control-token` (between the two services), `users`. Ports: 8080 gateway (`127.0.0.1` locally, behind Caddy
443 when hosted); 3000 and 8081 never published.

*Template build.* `templates/zap-editor/Dockerfile`: `debian:stable-slim` plus `git` and
`ca-certificates`, a static (`musl`) `zap` binary with the embedded web client and std, user `user`, the
working directory `/home/user`. No start command: the editor starts after the clone (values given at
creation do not reach a start command that was snapshotted at build time). Built by `zap-control template
build`, which uses a template builder added to `e2b-rs` (`Template::from_dockerfile`, `copy`, `build`; the
same REST calls as the official SDK against `POST /v3/templates`). `docker compose run --rm zap-control template build /usr/share/zap-editor` runs after every Zap release.

*Auth.* Local (`ZAP_AUTH=none`): no login; the gateway listens on `127.0.0.1` only and everybody who reaches it is
the person of `ZAP_PERSON`. Hosted (`ZAP_AUTH=token`): the gateway requires a bearer token or a login cookie (a file
with a token hash per person at first; a hub could replace it later, @hub), and every session has a host of its own,
because its page comes out of the sandbox and must not share an origin with others. In both modes the gateway adds the
person's participant token for the session (@security), which no client sees; the owner token stays
inside `zap-control`, `E2B_API_KEY` protects the sandbox API, and
sandboxes are created with `allow_public_traffic: false` so nothing bypasses the gateway.

*KVM and the fallback.* e2b-minimal needs `/dev/kvm` (a Linux host or a VM with nested virtualization),
cgroup v2 and about 20 GiB of disk; it checks this at start. Where KVM is missing (a laptop with Docker
Desktop, a cheap cloud VM, CI), `zap-control` uses its second backend: the port `SessionBackend` has the
adapters `E2b` and `LocalProcess`. `LocalProcess` clones into `zap-sessions/<session>`, spawns `zap edit
--web --listen 127.0.0.1:<free port>` as a child process of `zap-control` (killed on idle, restarted on the
next request), and the gateway forwards to that port. No isolation between sessions, so it is for local and
trusted use only; the compose profile `local` runs `zap-control` and `gateway` without the `e2b` service.

The setup is `deploy/compose.yaml`, with a `zap-control` service per backend so that only the local one mounts
`zap-sessions`; `docs/hosting-security.md` has the commands and the threat model.

`docker compose --profile kvm up` runs everything with sandboxes; `docker compose --profile local up` runs
without KVM. Hosted later: the same file plus the `hosted` profile (Caddy, `ZAP_AUTH=token`,
`ZAP_GATEWAY_ADDR=127.0.0.1:8080`), on a dedicated host or VM because the `e2b` container is privileged.

#decision[Own sandboxes: e2b-minimal plus a Rust `zap-control`][Closes decision M. The control service and
the gateway are one Rust binary on `e2b-rs`; E2B Cloud remains possible by pointing `E2B_API_URL` at it (the
gateway then adds the traffic access token). The editor server needs no change for any backend: it is `zap
edit --web` in a Linux VM or a child process.]

#risk[Privileged container and resume latency][e2b-minimal runs E2B's orchestrator in the host's namespaces;
it gets a host of its own when hosted. A paused session shows its first view 0.4 s after the first request (median of a
small board; 1.1 s with 5,000 parts, where 2 of 15 took longer than the budget of @perfbudgets); the web
client must show "resuming" and reconnect (it has to survive a server restart anyway, @editorserver).]

=== Project root and dependency projects

Opening a project works like opening a Git repository:

- `zap`, the language server and the editor search upward from the given path (or the current directory) for
  `zap.toml`; that folder is the project, and its files are the project's files. The search stops at the
  root of the Git repository (the folder with `.git`, itself included) or of the file system. It is one
  function, `zap_build::project::Project::discover`, over the port `Disk`; a file in no project is the root
  file of a project of its own folder.
- *No sub-projects.* A `zap.toml` below a project root is not a nested project: the outer project treats that
  folder as foreign (its files are not the outer project's modules) and reports `project.nested` once per
  folder, unless the folder is one of its dependencies (a vendored project). A
  monorepo may hold several projects side by side.
- *Dependency projects.* Code from another project is imported only after it is declared:

```toml
[dependencies]
shared = { path = "../shared-blocks" }          # another project on disk
radio  = { git = "https://…/radio.git", tag = "v1.4" }   # a Git dependency (@nextdeps)
```

  `use shared::psu::Buck` then works; the dependency's own `zap.toml` decides its language version and its own
  dependencies; the lock records its checksum. The editor shows dependency files read-only, with "open
  project" to edit them in their own session.

=== Git-aware files

The editor is not a Git client, but it shows what Git knows:

- The project panel marks files as modified, added (untracked files too), deleted, renamed (with Git's rename
  detection) and conflicted against `HEAD`, staged or not, from `gix` status on the server (native only; the
  browser gets it through the protocol), live while Git runs outside. Objects in the schematic and board can
  show the same marks (the diff view below).
- *Conflicts.* Git's three versions of the conflicted files, not the text with its markers, go through the tree
  merge (@mergemodel) again. The conflict view lists what is left as named object conflicts (path, property,
  base, ours, theirs). A person takes ours, theirs, both (two statements or runs of lines) or writes the text;
  the session then changes all files in one step that can be undone, writes them and stages them. Files without
  text are listed and settled elsewhere. With `zap merge` as Git's merge driver (`zap init`, @gitmerge), most
  conflicts never reach the user.
- Commits, branches and pushes stay with Git or the user's Git client; the session suggests a commit message
  (@sessions).
- *Port.* The `Vcs` port (status per file, the versions of files in conflict, the files and the date of a
  revision; its one write stages files; @ports) lives in `zap-base`; its adapter on `gix` in `zap-fs`. A
  revision is a `Disk` (`CommitDisk`), so a past state of the project is found and linked like the present one
  (`Project::world`). A change of `HEAD` reaches the session as a transaction of `git` (@undo). Pure crates never
  see Git.

=== The graphical diff and stable layout <nextdiff>

A diff of a board should look like a diff of text: what changed is red and green, everything else is grey and
in the same place. Two revisions (working tree against `HEAD`, or any two commits) are each compiled in the
same context, their scenes are matched by path, and the views draw:

#table(
  columns: (auto, 1fr),
  [Change], [Drawn as],
  [Added object], [green, the rest dimmed],
  [Removed object], [red outline at its old place],
  [Moved object], [old place red outline, new place green, an arrow between],
  [Changed value or part], [amber, the inspector shows old and new],
  [Changed connectivity], [the wires and tracks of affected nets amber; the net list diff in a panel],
)

The diff is only readable if layout that nobody edited does not move. Positions written in source do not
move by construction; what can move is everything the tools compute: auto-arranged schematic symbols and
wires, auto-placed parts, auto-routed spans, pours, labels.

This is what pinned results give (@pinned): the schematic arrangement, automatic placement and automatic
routing are solvers under the one solver contract, their results are pinned per subject and input
(@pinscope), and a rebuild reuses them or re-solves with least change (@runclass). Both revisions of a diff
carry their own pinned results, so the diff shows exactly what was re-solved. Pours, teardrops and stitching
are derived queries (@solverrule): they follow copper deterministically and are never pinned.

*As built.* `zap_build::compare` matches two builds by path and says of every change what it is about (part, net,
line of the bill of materials, board, place, copper, symbol) and what it means: another circuit (`electrical`), other parts
to buy (`supply`), another stated layout (`layout`), only a name (`naming`), or only a tool that solved anew (`solved`).

- *The two states* are any two of a revision, the texts as they are now and a context. An older state is built from its own
  files with its own pins, so nothing in it is solved with those of today. What only a tool did anew is blue in the
  pictures; lists count it and show it when asked.
- *One comparison, four ways out*: the queries `diff` and `revisions` (MCP, HTTP, command line), the views
  `ViewKey::Diff` of a session, the command "View: Compare Two Revisions" of the editor (`view.compare`, which an agent can
  send to a person's window), and `zap diff --view[=schematic|board|bom|nets] [OLD [NEW]]`, which writes SVG or PNG for a
  pull request.
- *In the editor* the overlay or both states side by side with one camera, below them the list, which one steps through with
  the arrow keys: the picture goes to the change. On the board one copper layer can be shown alone, which also leaves only
  the changes on it in the list. The bill of materials and the nets are the filters of the list.
- *A slow comparison stops nobody*: the server makes it on a thread of its own and sends the pictures when they are there.
  It is made again after an edit while the tab is open. The older board starts from the poured zones and the meshes of
  the newer one, and a sheet both have is drawn once. On the bench board of 5,000 parts (release, on a machine with a load
  of 40 to 50) the first comparison takes 8.9 s once the server has laid out its own board (14 s), the same one again
  nothing, its picture 0.1 s; an edit beside it is answered after 0.2 s and the comparison follows after 5.8 s
  (`budgets::the_diff_of_a_board_of_5000_parts`).
- The pictures of the old state are moved by the most common step of the symbols of a sheet, so an arranged sheet that
  only shifted as a whole does not count as moved.
=== Source pointers for everything <nextsource>

Like Typst's preview, every visible thing points to the code that made it. Today spans exist for instances,
placements and diagnostics; the rule becomes total:

- Every scene item carries a `Provenance`: the source span of the statement that created it, the path, and
  the chain of rules that changed it (transforms, overrides). Items produced by automatic tools
  point to the statement that asked for them and name the tool ("routed automatically for net `v3`, from
  `main.zap:41`"); wires point to the `connect`, port-block entry or net body that joined the net.
- Alt-click (and a context-menu entry) in any view opens the source at that span in a split beside it; moving
  the cursor in the code highlights what the statement produced in the views (two-way, as in Typst's preview).
- Exported SVGs carry the same data (`data-zap-path`, `data-zap-src`), so documents and the diff viewer keep
  the pointers (@nexttypst).
- A test (`zap-golden`) asserts that every scene item of the corpus has a provenance.

=== File renderers <nextrenderers>

A file is opened in a *renderer*. Which renderers apply depends on the file's kind, determined by its role in
the project, not only its extension:

#table(
  columns: (auto, 1fr),
  [File], [Renderers (first is the default)],
  [`zap.toml`], [Project form (from the manifest's JSON schema, with descriptions and choices), TOML code],
  [`*.zap` with a root module], [Schematic, Board 2D, Board 3D, BOM, Code],
  [`*.sch.zap`], [Schematic, Code],
  [`*.pcb.zap`], [Board 2D, Board 3D, Code],
  [`zap.lock`], [Lock viewer (parts, designators, quotes per context), TOML code],
  [`supply/**.json`], [Offer table, JSON tree],
  [`*.typ`], [Pages, Typst code (@nexttypst)],
  [`*.json` with `$schema` or a sibling `x.schema.json`], [Form from the schema, JSON tree, JSON code],
  [Other `*.toml`, `*.json`, `*.yaml`], [Tree, code],
  [`*.csv`], [Table, code],
  [`out/**.gbr`, drill files], [Gerber viewer (through `zap-io-gerber`'s reader), code],
  [Images, PDF, `*.md`], [Preview, code where it is text],
)

- *Preferred mode.* `zap.toml` `[editor] open = "preview"` (or `"code"`), and per kind
  (`[editor.open] zap = "schematic", toml = "code"`; `default` for the rest). Files under `out/` are read only. A click opens the preferred renderer; a tab can switch
  renderers, and a split can show two renderers of the same file.
- *Schema forms.* Where a schema is known, keys are rendered as fields with their descriptions, enums as
  choices, `oneOf` as a variant picker, defaults as placeholders; an edit writes the minimal text change into
  the TOML or JSON (comments kept, `toml_edit`). The schema of `zap.toml` is written in
  `zap-build` beside the readers of the manifest and shipped with the binary: the readers go key by key and the choices
  (fabs, lints, codes) are data of several crates, so no type has it all. Tests hold schema and readers together. A
  TOML file can name its schema in a leading comment, `#:schema <path>`.
- *Syntax highlighting for Zap* comes from `zap-syntax`'s lossless tree (token classes) plus semantic classes
  from the type checker (module, port, net, parameter, unit, meaning); the same classes feed the language
  server's semantic tokens. For other editors and GitHub, a `tree-sitter-zap` grammar is generated from
  `spec/grammar.md` and kept in the repository with a corpus test against `zap-syntax`.

*Crates.* A renderer registry in `zap-ui` (kind detection from path, project manifest and content; a
renderer's tools are commands of the one command registry, @commandregistry), form
renderer in `zap-kit` (generic over a schema), `zap-project` (manifest schema), `zap-protocol` (open file with a
renderer, generic file text sync for non-Zap files).

=== Precompiled WebAssembly modules <nextwasm>

@levels decided that code components are compiled WebAssembly. What is missing is the way to *use* a
precompiled module without building it, and a first real example.

```zap
extern module MeanderAntenna(
  f0: Frequency,
  path: Curve,                      // the shape to follow, drawn in the layout or imported (@nextimport)
  width: Length = 0.3mm,
  ambient stackup: Stackup,         // bound by the board with `with stackup: ..` (@ambient)
) -> [layout, body] from wasm("lib/antenna.wasm", sha256: "9f2c…") {
  port feed: Net
  out f_est: Frequency              // estimated resonance, reported back
  out length: Length
}

with stackup: main_stack                            // in the board: binds the ambient parameter
let ant = MeanderAntenna(f0: 2.45GHz, path: ant_spine) { feed: rf.out }
```

- *Loading.* `from wasm(path, sha256)` loads a module from the project or a dependency; the checksum is
  required and recorded in the lock. Packages may ship `.wasm` next to their `.zap` signature. The
  editor does no Rust: building the module is the package author's job (`cargo build --target
  wasm32-unknown-unknown`), as for Typst plugins.

==== ABI, host and limits <wasmabi>

- *ABI.* A minimal protocol first, in the style of Typst's plugins: the module exports
  `zap_abi_version` and one function per module, taking the parameters as bytes (a versioned, deterministic
  encoding of the plain forms, @datamodel) and returning a fragment as bytes, or an error. The module imports
  exactly `zap_abi.read_input` and `zap_abi.write_output` from a fixed, versioned host list; anything else is
  rejected at load (`wasm.import`); no WASI. The WIT component-model interface of @levels follows when a second
  language needs it.
- *Host.* The core may not depend on a WebAssembly runtime (pure crates, wasm32 build). `zap-lang` defines the
  port `CodeHost` (`fn call(&self, module: &ModuleBytes, function: &str, input: &[u8], limits: &CodeLimits) ->
  Result<Vec<u8>, CodeError>`, @ports); the one adapter is `zap-wasm` (adapter library, linked by `zap` and
  `zap-desktop`: `wasmtime` with exact fuel metering). Fuel and memory limits are build inputs: project values
  from `[limits]` (@zaptoml), clamped by toolchain constants, never by the host, and part of the memo key, so a
  design that builds on one machine builds on every machine. Only adapters with exact fuel metering are
  allowed; a browser adapter would need instrumented fuel and is not planned (the browser reaches modules
  through the editor server). Results are memoized by checksum, input bytes and limits.
- *SDK.* The guest side is the crate `zap-guest`: `exports! { fn Name(a: A, ..) -> Fragment { .. } }` generates the
  export and the (de)serialization from the signature, `record!` and `variants!` do it for structs and enums of Zap.
  The macros are declarative, so a module author builds no procedural macro crate, and the encoding
  (`zap_base::abi`) is the code the host uses. The same functions run natively, for tests.

*The antenna example* (`examples/antenna/`): a meander monopole that follows a user-given path (a construction
polyline in the layout) and is sized for a target frequency on the board's stackup. The Rust source lives in
`examples/antenna/gen/` and the built module in `examples/antenna/lib/antenna.wasm` with its checksum; the
design reads `f_est` and `assert`s it is within 2 % of `f0`; the module emits copper on the top layer, a
keepout on all layers below it and the feed port. It proves: geometry from parameters and a sketch input,
reported results, caching, and that the board, DRC and Gerber export treat generated copper like any other.
The frequency estimate is a textbook approximation and is labelled as such; no field solver (@vision).

== Views <nextviews>

=== The workbench: left dock, right dock, split centre

The canvas needs room. The workbench follows Zed: a left dock and a right dock, each showing *one* active
panel at a time, switched by an icon strip and toggled open or closed by a key (`Ctrl-B` left, `Ctrl-Alt-B`
right). The centre holds editor tabs in groups that split side by side or stacked, any number deep (code on
the left, schematic on the right). There is no bottom dock; findings and output are panels of the right dock
or tabs.

#table(
  columns: (auto, 1fr),
  [Dock], [Panels],
  [Left], [Project (files with Git marks), Outline (the design tree of the open module), Search, Library
    (parts and modules)],
  [Right], [Inspector, Findings, Layers, Quote, Session (participants, proposals, history), Diff],
)

- Layout (which panel is active, widths, splits, open tabs) is per user and per project in `.zap/workbench.json`
  (ignored by Git), restored on open; the browser keeps the same data in its local storage, per server and
  project.
- *Crates.* `zap-kit` (dock and split primitives exist; a dock with one active panel and an icon
  strip is new), `zap-ui` (`workspace.rs`, `panels.rs`).

=== Toolbars per view

Each renderer brings its tools; the shell only hosts them.

- A *view toolbar* across the top of each editor tab, with the tools of that renderer: schematic (select,
  wire, bus, label, place part, port, sheet, expand, focus), board (select, place, route, via, zone, measure,
  layer selector, view mode), 3D (orbit, section, explode), code (format, check, go to view), Typst (compile,
  export PDF). Reduced for code and data renderers.
- A *tool palette* down the left edge of the canvas for the drawing tools of schematic and board (the tools
  with a cursor mode), with keyboard shortcuts shown; the toolbar keeps the toggles and modes.
- Tools are data: every tool is a command of the one registry (@commandregistry; id, label, key, the views it does
  something in, arguments), and per view a list says which of them its toolbar and its palette hold. So the
  command palette, the toolbar, the tool palette, the context menu and the keys run the same, and an agent calls
  it by its id (`command.<id>`).
- What does not fit into a narrow pane goes into a menu at the end of the toolbar, the least needed first.

=== Canvas quality: anti-aliasing, rulers, grid

- *Anti-aliasing.* `zap-render` renders with `sample_count: 1` today, so thin lines and arcs stair-step. The
  canvas target gets 4x MSAA with a resolve (supported on WebGPU and WebGL2), and strokes get analytic
  coverage in the shader (a signed distance across the stroke width) so hairlines stay smooth at every zoom;
  text is already rendered by the GPU text path. Headless PNG output uses the same settings, so golden images
  change once (`zap-golden` hashes are regenerated in the same package).
- *Rulers* along the top and left of every 2D canvas: units of the view (mm, mil, inch), adaptive ticks, the
  cursor position marked, the selection's extent highlighted, a click-drag from a ruler creates a guide line
  (construction geometry in the view, not in the source, unless pinned).
- *Grid* always available: dots or lines, minor and major steps adaptive to zoom, origin marker; snap step and
  grid step per view (schematic 1.27 mm and 2.54 mm, board configurable, default 0.1 mm), set in the view
  toolbar and stored in the workbench state; a project default in `zap.toml` `[editor.grid]`.

=== Layout view modes: net colours

The board view gets a mode switch in its toolbar:

#table(
  columns: (auto, 1fr),
  [Mode], [Draws],
  [Layers], [As today: colour by layer, the active layer on top.],
  [Nets], [Copper coloured by net, the same colour the net has in the schematic; layers distinguished by
    opacity and outline (active layer opaque).],
  [Mixed], [Layer colours, with net colours for the focused or selected nets.],
)

Ratsnest lines are drawn in their net's colour in every mode. Net colours are deterministic (a palette indexed
by a hash of the net's path, avoiding neighbours of similar hue) and can be set by the user per net
(`style(v3, color: rgb("#e0a000"))` in `.sch.zap`, shared by both views). Rails and ground get fixed defaults (red family,
dark grey).

=== Focus rendering

- *Hover focus.* Hovering a wire highlights its whole net on the canvas (and every label of
  it); everything else dims. Hovering a part highlights all nets connected to it, each in its colour.
  Hovering a block symbol or an expanded submodule highlights all nets crossing its ports.
- *Sticky focus.* Double-click makes the focus sticky: a chip in the view toolbar ("Focus: net `v3`",
  "Focus: `u1` wiring") shows it, `Esc` or the chip's close button ends it. While sticky, hover adds nothing;
  selection still works.
- *Cross-probing.* The focus is part of the view state shared by the views of a session (opt-in per view), so
  the board shows the same nets highlighted as the schematic.
- *Where it lives.* `zap-client` view state (the focus set is computed from the scene's net ids, no
  round trip); rendering by a dim factor and a highlight layer in `zap-render`. An agent can set the focus
  (`view.focus`, a command of the registry, @commandregistry) to point a person at something: the window goes to
    a canvas that shows it, and the chip says who set it.

=== Sheet symbols as puzzle pieces <nextsheet>

Block symbols of submodules are puzzle pieces: a plain rectangle with a light fill, no hatching, and all
ports on *one* side. The side that connects to the outside has a shape that says which way the hierarchy goes.
The geometry is `zap_geom::schematic::symbol` (`piece.rs`).


#let piece(concave, pins) = {
  let w = 60pt
  let h = 90pt
  let d = 10pt
  let pts = if concave {
    ((0pt, 0pt), (w, 0pt), (w, 18pt), (w - d, 28pt), (w - d, h - 28pt), (w, h - 18pt), (w, h), (0pt, h))
  } else {
    ((0pt, 0pt), (w, 0pt), (w, 18pt), (w + d, 28pt), (w + d, h - 28pt), (w, h - 18pt), (w, h), (0pt, h))
  }
  box(width: w + 30pt, height: h, {
    place(polygon(fill: rgb("#eef3ea"), stroke: 1pt + rgb("#2f8f3f"), ..pts))
    for i in range(pins) {
      let x0 = if concave { w - d } else { w + d }
      place(dx: x0, dy: 34pt + i * 8pt, line(length: 14pt, stroke: 1pt + rgb("#2f8f3f")))
    }
  })
}

#figure(
  grid(columns: 3, gutter: 24pt,
    [#piece(true, 4) \ #text(size: 8pt)[block in the parent sheet: concave]],
    [#piece(false, 4) \ #text(size: 8pt)[port tab in the module's own sheet: convex]],
    [#box(width: 104pt, height: 90pt, {
      place(piece(true, 0))
      place(polygon(fill: rgb("#dfe9f7"), stroke: 1pt + rgb("#2f6fde"),
        (60pt, 8pt), (60pt, 18pt), (50pt, 28pt), (50pt, 62pt), (60pt, 72pt), (60pt, 82pt), (84pt, 82pt), (84pt, 8pt)))
      for i in range(4) { place(dx: 84pt, dy: 34pt + i * 8pt, line(length: 14pt, stroke: 1pt + rgb("#2f8f3f"))) }
    }) \ #text(size: 8pt)[expanded inline: the tab (blue) fills the notch]],
  ),
  caption: [The decided shapes, drawn with the ports on the right side. In its own sheet the tab stands at the
    right edge, its convex side with the ports turned to the circuit, as it does in the expanded block.],
)

#decision[Concave toward the parent, convex toward the child][The request: "the connection side to the super
sheet is concave, to the sub component convex", with the sketch of both shapes. Interpretation adopted:

- A *block* (a submodule drawn in its parent's sheet) has its ports on a *concave* edge: the notch faces the
  parent, whose wires plug into it.
- Inside the module's own sheet, the module's ports are drawn on a *convex* port tab at the sheet edge: the
  piece that plugs into the parent. Every module sheet has exactly one such tab (one side), replacing loose
  port symbols.
- *Expanded inline* (@nextexpand), the tab of the child sits in the notch of the block: the two shapes
  interlock and the ports line up on the wall, which shows that the block and the tab are the same interface.
  The body of the tab, with the names of the ports, stands outside of the box, and the parent's wires meet its
  flat side: the connector is on the edge, outside of everything the child draws.

Ports are on one side only, as requested; the side follows the block's orientation (`place(psu, at: .., mirror: true)`
moves them to the left; a block without a stated place turns to where most of its signals come from).
Interface ports appear as one bus pin each (@nextbus), which keeps one side short.
Confirm, because the sketch alone could also be read the other way round (decision B).]

=== Interfaces as buses <nextbus>

Packing and unpacking an interface (@language, "Nets and interfaces") becomes visible: where an interface
value is wired as a whole, the schematic draws one *bus*: a thick line (three times the wire width, in the
interface's colour) between interface ports; where its members leave to separate pins, *bus entries* (short
45° stubs labelled with the member name: `sda`, `scl`) break out of the bus.

- `USB2` is a bus with a nested `DiffPair`. A port with supplies and returns only (`Power`) keeps a rail symbol at each
  of its pins: as a bus it was taken apart into the same two symbols beside every block, for seven squares of width.
  `wire(a.rail, to: b.rail)` still draws one line between two of them.
- Blocks show an interface port as one bus pin; parts show member pins with an entry where they join the bus.
- The arranger routes a bus like one wire with a wider clearance; `wire(mcu.i2c, to: sensor.i2c, via: [..])` in
  `.sch.zap` routes a bus by hand. A bus pin hovered highlights all member nets (focus).
- Partial use (only `sda` of an `I2C` reaches a part) draws one entry; members that stay inside a bus to the
  next block are not drawn individually.
- *Model.* The schematic scene gets `Bus { interface path, members, polyline }` and `BusEntry { member,
  pin }`; the arranger treats an interface connection as one edge of the layout graph. `zap-sch`, `zap-scene`,
  `zap-render`.

=== Expanding a submodule inline <nextexpand>

A block can be expanded in place: the block grows into a box that contains the submodule's own schematic,
drawn at full scale, with the submodule's sheet as it is arranged when opened alone.

- *Rule for module sheets.* The port tab (the module's ports as seen inside) always lies *outside the bounding
  box* of the module's drawing, on one edge. Then the expanded box is the drawing's bounding box plus a margin,
  its wall is the tab's edge, and the ports sit on the wall exactly where the parent's wires attach. The
  arranger enforces the rule for every module sheet; a hand placement inside the margin is moved out with a
  warning.
- *Parent layout.* The parent is arranged with the block closed, so opening one makes no pinned position stale and
  closing it gives the old sheet back. In the view the block grows around its uppermost port, the sheet is cut along the
  edges of the closed block, and what lies beyond an edge moves away as far as the box needs, all by one distance:
  order and alignment stay (`zap_geom::schematic::Cut`). The wires are routed anew. Nothing of this is written to the
  source; the canvas names the symbols with a stated position that it draws elsewhere. Expansion is nested (expand
  inside an expanded box).
- *Persistence.* `expand(psu)` in the parent's `.sch.zap` (a presentation statement, written by the command
  `schematic.expand`: the key `e`, the toolbar, the menu of the block, or an agent); without it the block is collapsed.
  Edits inside an expanded box write to the submodule's schematic file, as when it is opened alone, and a position
  in the view is written as the one it has on its own sheet.
- *Several instances.* Each instance of a module expands with its own designators in the selected context
  (@nextctx); the drawing is the module's, shared.

=== Inspector as a localized tree <nextinspector>

The inspector shows fields as a tree instead of dotted paths: not `a.voltage` but an expandable `a`, whose row
shows the technical name and the label ("`a` — Pin A, enable input"), and under it `voltage`, `current`,
`meaning`, `purpose`, each with its label, value, origin and explanation (the evaluated fields with
explanations exist since the hardening round).

- The tree follows the module sections (@nextlang): parameters, ports, nets, content, results; under each,
  objects, then their fields.
- Labels come from the vocabulary (@nexttext) in the UI language; the technical name is always shown (it is
  what the source and an agent use). A toggle shows technical names only.
- Values render with units in the user's preferred notation; editing a value writes the source like today.

=== UI languages: English and Chinese

The UI ships in English and Simplified Chinese from the next release: Fluent files in `zap-ui` for the
chrome, the std translation modules for the design vocabulary (@nexttext), finding messages through the same
keys (`zap-diag` codes are the keys; messages get translation entries). Every user-visible string in `zap-ui`
and `zap-kit` goes through one `t!` lookup, and a check in `tools/` fails on string literals in view code.
CJK text needs a font: a subset of Noto Sans SC is loaded on demand in the browser (several megabytes; not in
the initial bundle) and the system font is used on desktop. Language follows the system, switchable in the
settings; numbers and units are not localized (decimal point, SI symbols) because they are engineering data.
What the engine says in sentences of its own (the lines and reasons of a quote, what an import leaves out, why there is no
route) stays English in the lock, on the command line and in the protocol. The UI finds the sentence in `zap_protocol::phrases`
and shows its message; the same check fails when the engine says something the table does not have.

== Typst and import <nextio>

=== Typst integration <nexttypst>

Three wishes: documents written in Typst that show Zap data (schematic, board, copper layers, 3D, BOM),
documentation generated from templates by one click, and Typst files opened in the editor as code or rendered.


*One data format, two ways to deliver it.* Zap exports a documentation data set; a Typst package reads it.
The same set is either written to disk (for the stock `typst` CLI and the Typst web app) or served as virtual
files by Zap's own embedded Typst (in the editor), so a document behaves the same in both places.

```
out/typst/<context>/            (or the virtual root /@zap/<context>/ inside the program)
  zap.json                       manifest: project, title, context, date, sheets, layers, views, files below
  schematic/<module>.svg        one SVG per module canvas (no pages), data-zap-path and
                                 data-zap-src on every element
  board/top.svg, bottom.svg, assembly-top.svg, assembly-bottom.svg, outline.svg, drill.svg,
  board/drills/<n>.svg, board/layers/<layer>.svg, board/3d-<view>.png      (iso, top, bottom)
  bom.json, bom.csv, nets.json, positions.json, ..   one file per query about the design without arguments
  findings.json, quote.json, prices.json, designators.json
  anchors.json                   per canvas: symbols, pins, labels and wires with their nets and places
  spans.json                     per drawing: box, design path and statement of each item, for click-to-source
```

```typ
#import "@zap/doc:0.1.0": project, schematic, layer, render3d, bom-table

#let p = project(file => path("/out/typst/Proto/" + file))     // a package reads only paths the document made
= Power supply
#schematic(p, "Psu", width: 100%)
#layer(p, "L1", width: 80%)
#bom-table(p, columns: ("designators", "qty", "mpn", "value"), lang: "zh")
#render3d(p, view: "iso")
```

- *Built:* `zap export --typst` writes the set above (`zap::doc::DataSet`), `zap.json` naming every file; a
  project without contexts has it in `default`. The drawings are on white, without the blurred masks of the canvas: Typst
  rasterizes a sheet of them for minutes. On a machine without a graphics adapter `views` is empty and the package says
  so. `quote.json` is the answer of the query `quote`, `prices.json` what the chosen parts cost. `anchors.json` is what documents cut a canvas into sheets by (@proschem).
- *The package* `zap-doc` (in `typst/zap-doc/` of this repository, later on Typst Universe) is plain Typst:
  it reads `zap.json` and the files it names with `read`/`image`/`json`, and provides functions per data kind
  plus templates (a schematic PDF set, fab drawing notes, a design review document, an assembly guide).
- *Generating documentation.* `zap doc --context Proto --template zap-doc:review` writes the data set and a
  `.typ` file instantiated from the template into `docs/` of the project, then compiles a PDF. In the editor
  the same is a context-menu entry and a toolbar button ("Generate documentation") with the template choice.
  The generated `.typ` is ordinary source the user edits afterwards. *Built:* `zap doc`; the document is
  `docs/<template>-<context>.typ`, never overwritten, the PDF `out/docs/<name>.pdf`. Templates: `review`, `schematic`, `fab`,
  `assembly`.
- *Typst in the editor.* The crate `zap-typst` (an adapter library linked only by applications, the only crate that depends on
  `typst`, `typst-ide`, `typst-layout`, `typst-pdf` and `typst-render`; Apache-2.0) implements Typst's `World` on a port for
  files. `*.typ` files open as their pages (renderer `document`) or as code, side by side if wanted. *Built:*
  the pages follow every change of the `.typ` file, of a file it reads and of the Zap design it shows; a document with an
  error keeps its last pages and lists the problems. `zap::doc::ProjectFiles` serves `/@zap/<context>/…` and `/out/typst/<context>/…`
  from the editor's compiled state, each file made when a document reads it, so a template needs no export before.
  Click-to-source works in two steps: `typst_ide::jump_from_click` finds the Typst source, and for embedded Zap images the
  marks of the drawing (those of `spans.json`) lead on to the Zap statement (@nextsource): a click selects the item and moves
  code on screen, a double or alt-click opens the code beside. "Save as PDF" gives the bytes of `zap doc`.
- *Where Typst runs.* In the editor server (native), not in the browser client: a thread of its own lays documents out, and the
  client asks for the pages in sight (queries `document`, `document_page`, `document_place`, `document_pdf`, which agents have
  too). Pages are PNG pictures in the width they are shown in: a page as SVG repeats every sheet and layer as markup that
  the client would have to draw again. This avoids putting the Typst compiler into the web bundle; whether
  that is ever wanted is open (the typst.ts web compiler is about 28 MB unpacked, unchecked for our use).

#decision[Export data set plus a Typst package first, embedded Typst second, a Zap plugin for Typst only if
needed][A Typst plugin containing the Zap compiler would have to receive the whole project as one byte
bundle (Typst cannot list directories, cannot read outside its root), runs in Typst's interpreter, and is
rebuilt from scratch on every edit. The export path needs no plugin, works with the stock Typst CLI and keeps
heavy work in Zap. The plugin (`zap-typst-plugin`, wasm-minimal-protocol, returning the same SVG and JSON)
stays possible because the data format is the same; it is not planned. Rejected: redrawing Zap graphics in
Typst code (two renderers to keep equal).]

#risk[Typst version churn][Typst's API changes between minor versions. `zap-typst` pins one version, and the
package `zap-doc` uses only stable Typst features; the data set carries a format version.]

=== DXF and SVG import <nextimport>

Mechanical outlines come as DXF, logos and artwork as SVG. Both become curves (@geomvalue): lines, arcs, circles and
polylines in nanometres, with Bézier curves, ellipses and splines as chords at most 1 µm away.

```zap
let outline = import_shape("mech/enclosure.dxf", layer: "BOARD")
board_outline(outline.closed())                                                   // board outline
let logo = import_shape("assets/logo.svg", fit: (12mm, 6mm))
marking(on: silk(top), shape: logo.painted().translate(by: (40mm, 5mm)))          // layer artwork, as painted
zone(gnd, on: bottom, area: outline.closed().offset(-1mm) - logo.closed())        // pour from a shape
keepout(import_shape("mech/keepout.dxf", layer: "KEEPOUT").closed())
```

- Usable wherever a sketch is: board outlines, cutouts, layer artwork (silkscreen, copper, mask), zones and
  pours, keepouts, footprint pads and courtyards (`package` modules), symbol graphics (`symbol` modules), and
  construction geometry for patterns (@nextpatterns).
- The import statement is source, the geometry is derived from the file: a changed file changes the design at the next
  build. DXF layers, blocks and units are selected by arguments; an SVG group by its id or its Inkscape label, with the
  same argument `layer`.
- A drawing may have several curves. `closed()` is the area inside its outlines (a board, a keepout), `painted()` the area
  the file paints (a logo).
- *Editor.* Drag a DXF or SVG onto the window, or run _Design: Import Drawing_: a dialog with a preview (part, size, target,
  position) writes the `import_shape` statement and copies the file into `assets/`. The command `design.import_drawing`
  and `zap import drawing FILE --as outline` do the same without a window.
- *Crates.* `zap_io::drawing` reads both formats (features `dxf`, `svg`) behind the port `DrawingReader` of `zap-geom`. The
  readers are our own, on `roxmltree` for the XML: `usvg` resolves text and filters we cannot use and drops ids and
  layers, and the `dxf` crate does not expand blocks.

=== Raster import with vectorization

PNG and JPEG (a logo, a scanned drawing, artwork) are vectorized into the same sketches:

```zap
let art = import_raster("/assets/mascot.png", width: 15mm, threshold: 40%, tolerance: 0.02mm, min_area: 0.05mm2)
marking(on: silk(top), shape: art.painted().translate(by: (20mm, 10mm)))
let photo = import_raster("/assets/cat.jpg", width: 30mm, trace: halftone(pitch: 0.5mm))
```

- *Modes.* `outline` (the edges of the ink: areas with holes), `centerline` (for line drawings: a line along the middle of
  each stroke, with a width of its own for `line` or as wide as the ink for `painted()`), `halftone` (dots whose area
  follows the darkness, for photographs; none, and no gap, is smaller than `smallest`).
- *Settings* are the arguments; the result is kept by the content of the file and the settings. The import dialog shows it
  live while the threshold moves. Lines and spots too thin for the fab, and gaps too narrow for it, are said by the design
  rules (`drc.silk_width`, `drc.track_width`, `drc.silk_gap`, `drc.copper_gap`), as of any other shape; `min_area` closes
  small holes.
- *Deviation.* Stated by `tolerance` (by default half a pixel) and measured in `zap-io/tests/pictures.rs` against the pixels
  and against the shapes another program drew.
- *Algorithm* (`zap_io::raster`). Threshold, marching squares along the edges, Douglas-Peucker; thinning that keeps how the
  ink hangs together, followed from fork to fork; the mean of each cell for the halftone.
- *Libraries.* `png` and `zune-jpeg` read the files, the latter without its code for AVX2 and NEON. The tracing is our own:
  `vtracer` 1.1 (MIT or Apache-2.0) computes with the `hypot` and `acos` of the platform, states no deviation and has no
  halftone; `contour` 0.13 has edges only and puts points before others in quadratic time; `potrace` and `autotrace` are GPL.
  `jpeg-decoder` is only maintained for its lossless mode.
- Not built: fitting of arcs, a halftone of lines, more than one level or colour.

== Dependencies and trust <nextdeps>

=== Dependency management

A project depends on four kinds of packages, all through one mechanism:

#table(
  columns: (auto, 1fr),
  [Kind], [Content],
  [Zap library], [Modules, parts, footprints, symbols, checks, contexts written in Zap (std is one).],
  [WebAssembly module], [A precompiled code module (@nextwasm) with its Zap signature file.],
  [Translation module], [`translations` modules for a language and a namespace (@nexttext).],
  [Part library], [Curated part data and supply adapters' snapshots (@nextlibs), e.g. a company library.],
)

```toml
# zap.toml
[dependencies]
shared   = { path = "../shared-blocks" }                    # another project on disk
antenna  = { git = "https://github.com/acme/zap-antenna", rev = "4f2c9e1" }
acme-lib = { git = "https://git.acme.local/hw/parts", tag = "v0.7.2" }
zh-extra = { path = "vendor/zh-extra" }                      # a vendored translation package
# from 1.0, if a registry exists: radio = { registry = "..", version = "^1.4" }
```

- *A package is a project.* It has a `zap.toml` with `[package] name, version, kind` (any mix of the four
  kinds) and its files; `use antenna::MeanderAntenna` imports from it. There are no nested projects
  (@nextproject); a package is always a separate root.
- *Versions.* Before 1.0 every dependency is pinned exactly (a path, or a Git revision or tag resolved to a
  commit); there are no version ranges, because 0.x promises no compatibility (@next10). From 1.0 packages
  use semantic versions with the mechanical breaking-change rule of @core "Versioning", and ranges become
  allowed.
- *Lock.* `zap.lock/packages.toml` (@pinlock) has one line per package under `[packages]`: the commit and what was asked
  for (`tag v0.7.2`), the content hash of its files, and for WebAssembly modules the module's own hash, which `extern
  module .. from wasm(.., sha256: ..)` repeats. The content hash is the SHA-256 of what `sha256sum` prints for the
  files sorted by the bytes of their paths, so anybody can compute it. `zap deps update` writes the file through the lock
  owner (@lockowner); every build verifies all files before it reads one. A package from Git or `vendor/` with
  other files is the error `deps.checksum`. A project on disk is there to be worked on, so there another content
  is the warning `deps.changed`, until `zap deps update` locks it. std is recorded with its version and content hash;
  another std is the information `deps.std`, since a newer zap brings its own.
- *What a package is made of.* Every file but links, submodules, hidden files and build output (`out`, `build`, `target`,
  `node_modules`). Names some system cannot hold, names that differ only in case, and packages beyond 10 000 files or
  256 MiB (32 MiB a file) are refused. A repository is fetched into a scratch directory and read from its objects: nothing
  is checked out, so no hook, filter or submodule runs. Git LFS files stay pointers.
- *Addresses.* `https://`, `ssh://` (or `git@host:path`) and `file://`. An address with a password is refused; Git's
  credential helpers and SSH keys work. A path in a package from Git does not leave the package, and a package from another
  machine cannot name a `file://` repository.
- *Resolution.* Path dependencies are read in place; Git dependencies are fetched once into the cache. Two
  dependencies that need the same package at different commits are an error before 1.0 (`deps.conflict`,
  listing both paths), not a silent duplicate.
- *Offline cache.* `~/.cache/zap/packages/<hash>/` (or `ZAP_PACKAGES`), content-addressed and shared by all projects; a build
  never touches the network once the cache holds every locked hash (`zap deps fetch` fills it, CI caches it).
  In the browser the editor server owns the cache; in a hosted sandbox it is part of the template or fetched
  on session start.
- *Vendoring.* `zap deps vendor` copies every dependency into `vendor/<name>@<hash>/` and rewrites nothing else: the lock
  hashes stay the same, and a vendored project builds without Git or network. A Git dependency is taken from `vendor/`
  before the cache, a project on disk only when it is not at its place. Copies the lock no longer has are deleted,
  other directories in `vendor/` are left alone.
- *Merge.* The pin file merges by package. One both branches changed differently stays as the base has it, so the next
  build says `deps.unlocked` and `zap deps update` decides.
- *Later, if built.* A registry (possibly on a hub, @hub) with `version` ranges, publishing (`zap publish`),
  and signatures (a package signed by its publisher, verified against keys pinned in `zap.toml`). The lock and
  the cache format are designed so that signatures are an additional field, not a new format.

*Crates.* `zap-lang` (manifest, resolution as a query of the build graph), `zap-build` (the `[packages]` pin file,
verification), the `zap` application (fetching, cache, vendoring; the only place with network and Git I/O),
`zap-fs` (the cache behind the `World` port).

=== Security of imported code <wasmtrust>

Two kinds of foreign code run during a build: WebAssembly modules (@nextwasm) and Zap code mode in
`transform`, `fn` and `gen` from dependencies. Zap code mode is safe by construction (no I/O, no recursion,
bounded loops, a step budget; @codemode); WebAssembly needs an enforced sandbox.

#table(
  columns: (auto, 1fr),
  [Capability], [Rule for a WebAssembly module],
  [Imports], [Exactly `zap_abi.read_input` and `zap_abi.write_output` (@wasmabi); no WASI, no other host
    functions. A module that imports anything else is rejected at load (`wasm.import`).],
  [Network, file system, environment], [Not reachable. Declared inputs (`import_data("pins.csv")`) are read by
    the host, hashed into the lock and passed in as bytes.],
  [Time and randomness], [No clock, no random source; NaN canonicalization and no relaxed SIMD, so results are
    bit-identical on every platform.],
  [Threads], [Disabled (no shared memory, no atomics proposal).],
  [Fuel], [`wasmtime` fuel per call, from the project's `[limits] wasm_fuel` clamped by a toolchain constant;
    a build input, never a host setting. Running out is the finding `wasm.error`, not a hang.],
  [Memory], [A limit per instance from `[limits]` (default 256 MiB), clamped by a toolchain constant, never by
    the host, so a module that fits on one machine fits on every machine; growth beyond it traps.],
  [Wall time], [An epoch deadline as a second guard for the editor's responsiveness only; hitting it cancels
    the preview and never becomes a build result (fuel stays the
    deterministic limit).],
  [Stack], [The module itself counts how deep its calls nest, in slots of its own code (parameters, locals,
    operands), at most 65536; `zap-wasm` adds the counting before it compiles. So a recursion ends at the same call on
    every machine. The native stack is large enough for every module within the limit.],
  [Compilation], [Bounded by a measure of the code (instructions, blocks, locals) per function and per module, so no
    module keeps a build busy before its first instruction; larger ones are the finding `wasm.error`.],
)

- *wasmtime configuration* (in `zap-wasm`): Cranelift with `consume_fuel`, `epoch_interruption`,
  `wasm_threads(false)`, `wasm_relaxed_simd(false)`, `cranelift_nan_canonicalization(true)`, a
  `ResourceLimiter` for memory and tables, `max_wasm_stack`, a fresh `Store` per call, and a module cache keyed
  by (module hash, `wasmtime` version, configuration hash), on disk under the same key.
- *Provenance.* A module runs only if its hash equals the one in the lock and in its `extern module`
  declaration; the inspector shows where it came from (package, commit, file).
- *Trust is per project.* A WebAssembly module that is new to the project or whose hash changed (a dependency
  update, a pull) is *untrusted* until a person accepts it ("`antenna` 0.3 → 0.4 adds a new module
  `antenna.wasm`, 412 kB: trust?"). Accepted hashes are recorded in `zap.toml` `[trust]` (committed, reviewed
  like code) and checked against the lock, so every machine and CI build the same design. An untrusted module is
  the error `wasm.untrusted`, which blocks every output of its context: the design is never silently built
  without it. Trust in `trust.toml` of the project's state (personal, @security) only unblocks a local preview; such a build is
  marked *not reproducible* and refused by `zap export`. CI and `zap build` accept only `[trust]` or the
  `--trust` flag.
- *Only humans trust.* No MCP or HTTP operation changes trust, and a transaction of an agent or a command touching
  `[trust]` is always a proposal (@security). The editor asks under "WebAssembly Modules", per dependency; the request
  names checksums, so a person accepts the bytes they were shown. Files written into the main working tree have the
  owner's rights, as everywhere in the session: keeping an agent out of it is the sandbox's work. Zap code from dependencies needs no prompt, but the editor marks transforms
  from dependencies so a person sees which outputs foreign code changed.
- *Hosted.* The same limits hold inside an editor sandbox (@nexte2b): the sandbox isolates the session from
  the host and other sessions; the WebAssembly limits isolate the build from the module. Trust in a hosted
  session is the project's `[trust]` section; a user's personal trust gives a preview only, as above.

*Crates.* `zap-wasm` (host, configuration, limits), `zap-lang` (`CodeHost` port, trust as an input of the build
graph), `zap-ui` (prompt), `zap` (trust in `zap.toml` and `trust.toml` of the state, `--trust`).

#risk[Trust fatigue][Prompts that appear on every update are clicked away. Prompts are only for WebAssembly
(Zap code is safe by construction), group all modules of one dependency update into one decision, and show the
diff of signatures and the source link.]
== Before and after: what the source looks like <nextsamples>

The "before" blocks are code of language 0.3 as it was in this repository (main `0658eb8`, paths of that day), shortened only
where marked with `// …`. The "after" blocks are language 0.4 as planned in this chapter and in @corerebuild: module
header parameters, kinds, `connect` and port blocks with `_: nc`, `default` and `transform`, `title`, and the
std fact calls (`place`, `zone`, `route`, `require`, `purpose`, `near`, ..) instead of dedicated statements.
A fact call whose first argument is one instance is kept by the formatter directly under that instance's `let`.

=== The sensor node: `LedBar`

Before (`examples/sensor-node/src/main.zap`):

```text
/// `n` LEDs, each through a series resistor sized from the rail voltage and the LED's forward voltage.
component LedBar {
  param n: Int = 4
  /// The LED current every part combination must give. The LTST-C191KGKT's VF spread (1.9 to 2.4 V) on a
  /// 3.3 V rail lets one resistor value hold the current to about ± 27 % at best: ± 20 % has no solution
  /// (`field.empty` on `r.value`).
  param i_led: Current = 5mA ± 30%
  port rail: Power
  port data: [Net; n]

  let led: [LtstC191kgkt; n] = LtstC191kgkt()
  // The resistor must give a current within `i_led` for every rail voltage and forward voltage the parts
  // allow: the highest current at the highest rail and lowest VF, the lowest at the opposite.
  let r: [Resistor; n] = Resistor(
    value: (rail.voltage.max - led[index].v_f.min) / i_led.max .. (rail.voltage.min - led[index].v_f.max) / i_led.min,
    package: Chip(I0402),
  )
  data ~ r.a; r.b ~ led.anode; led.cathode ~ rail.gnd

  // A row of LEDs with their resistors below, 3 mm apart.
  gen {
    for i in 0..n {
      place led[i] at (i * 3mm, 0mm) rot 90deg
      place r[i] at (i * 3mm, -2.5mm) rot 90deg
    }
  }

  assert n * i_led <= rail.current_max
}
```

After:

```zap
// led_bar.zap
/// `n` LEDs, each through a series resistor sized from the rail voltage and the LED's forward voltage.
module LedBar(
  n: Int = 4,
  /// The LED current every part combination must give. The LTST-C191KGKT's VF spread (1.9 to 2.4 V) on a
  /// 3.3 V rail lets one resistor value hold the current to about ± 27 % at best: ± 20 % has no solution
  /// (`field.empty` on `r.value`).
  i_led: Current = 5mA ± 30%,
) title text("LED bar", zh: "LED 指示灯条") {
  port rail: Power
  port data: [Net; n]

  let led: [LtstC191kgkt; n] = LtstC191kgkt() { cathode: rail.gnd }
  // The resistor must give a current within `i_led` for every rail voltage and forward voltage the parts
  // allow: the highest current at the highest rail and lowest VF, the lowest at the opposite.
  let r: [Resistor; n] = Resistor(
    value: (rail.voltage.max - led[index].v_f.min) / i_led.max .. (rail.voltage.min - led[index].v_f.max) / i_led.min,
    package: Chip(I0402),
  ) { a: data, b: led[index].anode }

  assert n * i_led <= rail.current_max

  out i_total: Current = n * i_led
}

// led_bar.pcb.zap: a row of LEDs with their resistors below, 3 mm apart, one pattern point per element
place(led, at: axis(n: n, pitch: 3mm), rot: 90deg)
place(r, at: axis(n: n, pitch: 3mm, origin: (0mm, -2.5mm)), rot: 90deg)
```

What changed: `LedBar` moves to its own file pair; parameters in the header; the three `~` lines are port
blocks (`a: data` joins element `k` of `data` to `r[k].a`, @broadcast); the `gen` loop is two `place` calls
over a pattern in the layout file (a pattern of `n` points applies element-wise to a collection of `n`, the
same rule); `title` for the views and the BOM; `out` exposes the total current to the parent.

=== The sensor node: USB input, LDO, MCU, I2C sensor with pull-ups, placement

Before (`examples/sensor-node/src/main.zap`, excerpt):

```text
component Main {
  port usb: Power
  port uart: UART
  port usb_d: DiffPair
  port sense: Net
  // USB 2.0 VBUS.
  usb.voltage = 5V ± 5%

  net vbus
  net vin
  net v3 is Supply
  net avcc
  net vcore
  net gnd is Return
  net boot
  net status
  net io
  usb.gnd ~ gnd

  // The receptacle: both data pairs joined, CC pulled down (a sink), the shield on ground.
  let j_usb = Usb4105() {}
  j_usb.pin[Vbus] ~ usb.vcc; j_usb.pin[Gnd] ~ gnd; j_usb.pin[Shield] ~ gnd
  j_usb.pin[Dp1] ~ usb_d.p; j_usb.pin[Dp2] ~ usb_d.p; j_usb.pin[Dn1] ~ usb_d.n; j_usb.pin[Dn2] ~ usb_d.n
  net cc1
  net cc2
  j_usb.pin[Cc1] ~ cc1; j_usb.pin[Cc2] ~ cc2
  j_usb.pin[Sbu1] ~ nc; j_usb.pin[Sbu2] ~ nc
  let r_cc1 = Resistor(value: 5.1kΩ ± 1%, package: Chip(I0402)) { a: cc1, b: gnd } for PullDown(cc1)
  let r_cc2 = Resistor(value: 5.1kΩ ± 1%, package: Chip(I0402)) { a: cc2, b: gnd } for PullDown(cc2)
  // … ESD array, ferrite bead, TVS, reverse-polarity diode, bulk capacitor

  let supply = Power { vcc: vin, gnd: gnd }
  supply.voltage = 4.4V .. 5.25V
  supply.voltage = vin.voltage
  let rail = Power { vcc: v3, gnd: gnd }
  rail.voltage = v3.voltage

  // A CMOS LDO, always on, with its input and output capacitors. The output capacitor keeps enough of its
  // capacitance at 3.3 V of DC bias (`c_eff`, std::passive::Capacitor).
  let ldo = Ap2112k33() { vin: vin, vout: v3, gnd: gnd, en: vin }
  let c_in = Capacitor(value: 1µF ± 10%, v_rated: >= 10V, dielectric: X7R, package: ChipCap(I0805)) {
    a: vin,
    b: gnd,
  }
  let c_out = Capacitor(value: 1µF ± 10%, v_rated: >= 10V, dielectric: X7R, package: ChipCap(I0805)) {
    a: v3,
    b: gnd,
  }
  c_out.v_bias = 3.3V
  rail.current_max = ldo.i_out_max
  assert supply.voltage >= rail.voltage + ldo.v_dropout
  assert c_out.c_eff >= 0.5µF

  let mcu = Rp2040() {
    pwr: rail,
    usb: usb_d,
    vreg_vin: v3,
    usb_vdd: v3,
    vreg_vout: vcore,
    dvdd: vcore,
    adc_avdd: avcc,
    testen: gnd,
    qspi_ss: boot,
  }
  // Decoupling right at the MCU's IO supply pins (placed in main.pcb.zap, next to the pin it serves).
  let c_mcu = Capacitor(value: 100nF ± 10%, v_rated: >= 6.3V, dielectric: X7R, package: ChipCap(I0402)) {
    a: v3,
    b: gnd,
  } for Decoupling(mcu.pwr.vcc)
  // … core capacitor, flash, analog filter, crystal, analog input
  mcu.gpio0 ~ uart.tx; mcu.gpio1 ~ uart.rx
  mcu.gpio25 ~ status; mcu.gpio15 ~ io

  // The temperature sensor on I2C0 (GPIO4 SDA, GPIO5 SCL) at address 0x48 (A0 to A2 low).
  let sensor = Tmp1075() { pwr: rail, a0: gnd, a1: gnd, a2: gnd }
  sensor.alert ~ nc
  let bus = I2C { sda: mcu.gpio4, scl: mcu.gpio5, speed: 100kHz }
  sensor.i2c ~ bus
  let I2C { sda, scl, .. } = bus
  let r_sda = Resistor(value: 4.7kΩ ± 5%, package: Chip(I0402)) { a: v3, b: sda } for PullUp(sda)
  let r_scl = Resistor(value: 4.7kΩ ± 5%, package: Chip(I0402)) { a: v3, b: scl } for PullUp(scl)

  // … UART header, mounting holes
  let bar = LedBar(n: 4) { rail: rail }
  bar.data[0] ~ mcu.gpio16; bar.data[1] ~ mcu.gpio17; bar.data[2] ~ mcu.gpio18; bar.data[3] ~ mcu.gpio19

  // USB comes in at the left edge; power flows to the right into the MCU and the sensor.
  place j_usb at (5mm, 20mm) rot 270deg
  place r_cc1 at (11mm, 29mm)
  place r_cc2 at (11mm, 11mm)
  place ldo at (24mm, 20mm)
  place c_in at (20.5mm, 19.5mm) rot 90deg
  place c_out at (27.5mm, 19.5mm) rot 90deg
  place mcu at (37mm, 20mm) rot 90deg
  // …
}
```

After (`main.zap`, the same excerpt):

```zap
board Main(edition: Edition = Base) title text("Sensor node", zh: "传感器节点") {   // enum Edition { Base, Pro }
  // Interface
  port usb: Power { voltage: 5V ± 5% }            // USB 2.0 VBUS
  port uart: UART
  port usb_d: DiffPair
  port sense: Net

  // Nets
  net vbus
  net vin
  net v3 is Supply
  net avcc
  net vcore
  net gnd is Return { usb.gnd }
  net boot
  net status title text("Status LED", zh: "状态指示") { mcu.gpio25 }
  net io { mcu.gpio15 }
  net cc1
  net cc2

  // Content
  // The receptacle: both data pairs joined, CC pulled down (a sink), the shield on ground.
  let j_usb = Usb4105() {
    pin[Vbus]: usb.vcc, pin[Gnd]: gnd, pin[Shield]: gnd,
    pin[Dp1]: usb_d.p, pin[Dp2]: usb_d.p, pin[Dn1]: usb_d.n, pin[Dn2]: usb_d.n,
    pin[Cc1]: cc1, pin[Cc2]: cc2,
    _: nc,                                          // SBU1, SBU2
  }
  let r_cc1 = Resistor(value: 5.1kΩ ± 1%, package: Chip(I0402)) { a: cc1, b: gnd }
  purpose(r_cc1, PullDown(cc1))
  let r_cc2 = Resistor(value: 5.1kΩ ± 1%, package: Chip(I0402)) { a: cc2, b: gnd }
  purpose(r_cc2, PullDown(cc2))
  // … ESD array, ferrite bead, TVS, reverse-polarity diode, bulk capacitor

  let supply = Power { vcc: vin, gnd: gnd, voltage: 4.4V .. 5.25V }
  supply.voltage = vin.voltage
  let rail = Power { vcc: v3, gnd: gnd }
  rail.voltage = v3.voltage

  // A CMOS LDO, always on, with its input and output capacitors. The output capacitor keeps enough of its
  // capacitance at 3.3 V of DC bias (`c_eff`, std::passive::Capacitor).
  let ldo = Ap2112k33() { vin: vin, vout: v3, gnd: gnd, en: vin }
  let c_in = Capacitor(value: 1µF ± 10%, v_rated: >= 10V, dielectric: X7R, package: ChipCap(I0805)) {
    a: vin, b: gnd,
  }
  let c_out = Capacitor(value: 1µF ± 10%, v_rated: >= 10V, dielectric: X7R, package: ChipCap(I0805)) {
    a: v3, b: gnd,
  }
  c_out.v_bias = 3.3V
  rail.current_max = ldo.i_out_max

  let mcu = Rp2040() {
    pwr: rail, usb: usb_d,
    vreg_vin: v3, usb_vdd: v3, vreg_vout: vcore, dvdd: vcore, adc_avdd: avcc,
    testen: gnd, qspi_ss: boot,
    gpio0: uart.tx, gpio1: uart.rx,
    _: nc,                                          // every GPIO this module does not connect
  }
  // Decoupling right at the MCU's IO supply pins (placed in main.pcb.zap, next to the pin it serves).
  let c_mcu = Capacitor(value: 100nF ± 10%, v_rated: >= 6.3V, dielectric: X7R, package: ChipCap(I0402)) {
    a: v3, b: gnd,
  }
  purpose(c_mcu, Decoupling(mcu.pwr.vcc))
  // … core capacitor, flash, analog filter, crystal, analog input

  // The temperature sensor on I2C0 (GPIO4 SDA, GPIO5 SCL) at address 0x48 (A0 to A2 low).
  let bus = I2C { sda: mcu.gpio4, scl: mcu.gpio5, speed: 100kHz }
  let I2C { sda, scl, .. } = bus
  let sensor = Tmp1075() { pwr: rail, i2c: bus, a0: gnd, a1: gnd, a2: gnd, alert: nc }
  let r_sda = Resistor(value: 4.7kΩ ± 5%, package: Chip(I0402)) { a: v3, b: sda }
  purpose(r_sda, PullUp(sda))
  let r_scl = Resistor(value: 4.7kΩ ± 5%, package: Chip(I0402)) { a: v3, b: scl }
  purpose(r_scl, PullUp(scl))

  // … UART header, mounting holes
  let bar = LedBar(n: 4) { rail: rail, data: [mcu.gpio16, mcu.gpio17, mcu.gpio18, mcu.gpio19] }

  // Rules
  assert supply.voltage >= rail.voltage + ldo.v_dropout
  assert c_out.c_eff >= 0.5µF
}
```

Before (`main.pcb.zap`, excerpt):

```text
// The board: a rectangle around every part (the mounting holes included) with rounded corners.
outline fits parts + 1mm radius 2mm

// Decoupling at the MCU pin it serves, the crystal's load capacitors at the crystal's pads.
place c_mcu near mcu.pwr.vcc within 2.5mm rot 90deg
place c_x1 near y1.a within 2mm rot 90deg
place c_x2 near y1.b within 2mm rot 90deg

// The I2C pull-ups in a row, 2 mm apart, starting at the locked `r_sda`.
place [r_sda, r_scl] column 2mm

zone gnd on top clearance 0.3mm thermal(spoke: 0.3mm, gap: 0.25mm)
zone gnd on bottom clearance 0.3mm thermal(spoke: 0.3mm, gap: 0.25mm)

// Power, 0.5 mm wide: the receptacle through the bead, the diode and the bulk capacitor into the LDO.
track vbus_in: j_usb.pin[Vbus] -> esd.vbus -> fb.a auto width 0.5mm
track vbus: fb.b -> tvs.cathode -> d_rev.anode auto width 0.5mm
track vin: d_rev.cathode -> c_bulk.a -> c_in.a -> ldo.vin auto width 0.5mm

route all auto width 0.2mm clearance 0.15mm
route v3 auto width 0.4mm clearance 0.15mm
```

After (`main.pcb.zap`):

```zap
// The board: a rectangle around every part (the mounting holes included) with rounded corners.
board_outline(fits(all, margin: 1mm), radius: 2mm)

// The parts placed by hand (moved here from the circuit file: circuit files hold no layout facts).
place(j_usb, at: (5mm, 20mm), rot: 270deg)
place(r_cc1, at: (11mm, 29mm))
place(r_cc2, at: (11mm, 11mm))
place(ldo, at: (24mm, 20mm))
place(c_in, at: (20.5mm, 19.5mm), rot: 90deg)
place(c_out, at: (27.5mm, 19.5mm), rot: 90deg)
place(mcu, at: (37mm, 20mm), rot: 90deg)

// Decoupling at the MCU pin it serves, the crystal's load capacitors at the crystal's pads.
place(c_mcu, rot: 90deg)
near(c_mcu, mcu.pwr.vcc, max: 2.5mm)
place(c_x1, rot: 90deg)
near(c_x1, y1.a, max: 2mm)
place(c_x2, rot: 90deg)
near(c_x2, y1.b, max: 2mm)

// The I2C pull-ups in a row, 2 mm apart, starting at the locked `r_sda`.
align([r_sda, r_scl], shape: column, pitch: 2mm)

let gnd_top = zone(gnd, on: top, clearance: 0.3mm, connect: thermal(spoke: 0.3mm, gap: 0.25mm))
let gnd_bottom = zone(gnd, on: bottom, clearance: 0.3mm, connect: thermal(spoke: 0.3mm, gap: 0.25mm))

// Power, 0.5 mm wide: the receptacle through the bead, the diode and the bulk capacitor into the LDO.
let vbus_in_track = track([j_usb.pin[Vbus], esd.vbus, fb.a], width: 0.5mm)
let vbus_track = track([fb.b, tvs.cathode, d_rev.anode], width: 0.5mm)
let vin_track = track([d_rev.cathode, c_bulk.a, c_in.a, ldo.vin], width: 0.5mm)

route(all, width: 0.2mm, clearance: 0.15mm)
route(v3, width: 0.4mm, clearance: 0.15mm)
```

A fact that something must refer to (a track, a zone) is bound with `let`; its path is the name, as the
`track name:` form gave it before. Spans between the listed points are routed automatically unless the call
gives nodes. Before and after the schematic file (`main.sch.zap`):

```text
// Before
place j_usb at (20mm, 185mm)
place esd near j_usb.pin[Dn2]
place y1 near mcu.xin rot 270deg
label boot as in
label mcu.gpio29 as nc
```

```zap
// After
place(j_usb, at: (20mm, 185mm))
near(esd, j_usb.pin[Dn2])
place(y1, rot: 270deg)
near(y1, mcu.xin)
label(boot, style: input)
expand(bar)                                       // draw the LED bar inline (@nextexpand)
```

=== std: a generic part, a manufacturer part, a block

Before (`std/passive.zap`, `std/parts.zap`, `std/active.zap`):

```text
/// A resistor. `value` carries the tolerance and the nominal (`10kΩ ± 1%`: `value.nominal` is `10kΩ`,
/// `value.tol` is `-1% .. 1%`).
component Resistor {
  param symbol: Symbol = Resistor
  param package: Package = Unspecified
  param value: Resistance
  /// Rated power at the rated ambient temperature.
  param power_rated: Wattage
  /// Temperature coefficient of the resistance (`<= 100ppm / 1K`).
  param tcr: TemperatureCoefficient
  param v_rated: Voltage
  port a: Net
  port b: Net
}

component Ap2112k33 {
  param part: PartId = PartId {
    manufacturer: "Diodes Incorporated",
    mpn: "AP2112K-3.3TRG1",
    datasheet: "https://www.diodes.com/assets/Datasheets/AP2112.pdf",
    source: Datasheet,
  }
  param second_sources: String = "TECH PUBLIC=AP2112K-3.3TRG1"
  param package: Package = Sot23(5)
  /// ds "SOT25 suggested pad layout": Z 3.20, G 1.60, X 0.55 (Y 0.80).
  param land: Land = Land { z: 3.2mm, g: 1.6mm, x: 0.55mm }
  param pads: String = "vin=1 gnd=2 en=3 vout=5"
  field v_out: Voltage = 3.3V ± 1.5% because "ds electrical characteristics, output voltage accuracy"
  field i_out_max: Current = 600mA because "ds features; electrical characteristics, IOUT"
  /// Dropout at 600 mA.
  field v_dropout: Voltage = <= 400mV because "ds electrical characteristics, dropout at 600 mA, max"
  /// Quiescent current.
  field i_q: Current = <= 80µA because "ds electrical characteristics, ground current, max"
  port vin: Net
  port vout: Net
  port gnd: Net
  port en: Net

  spec vin { require abs_max voltage: <= 6.5V because "ds absolute maximum ratings, VCC" }
  spec vin { require voltage: 2.5V .. 6V because "ds recommended operating conditions" }
  spec vout { provide voltage: 3.3V ± 1.5%, current: <= 600mA because "ds features" }
  vout.voltage = v_out
}

/// A linear regulator block from `input` to `output`, always enabled, with input and output capacitors.
component Ldo {
  /// The package of the regulator and of its two capacitors.
  param package: Package = Unspecified
  param cap_package: Package = Unspecified
  param v_out: Voltage
  param i_out_max: Current
  param v_in_max: Voltage
  /// Dropout at `i_out_max`. …
  param v_dropout: Voltage = 50mV .. 1.5V
  port input: Power
  port output: Power

  let u = LdoPart(v_out: v_out, i_out_max: i_out_max, v_in_max: v_in_max, package: package) {
    vin: input.vcc,
    vout: output.vcc,
    gnd: input.gnd,
    en: input.vcc,
  }
  let c_in = Capacitor(value: >= 1µF prefer 10µF, v_rated: >= v_in_max, dielectric: X7R, package: cap_package) {
    a: input.vcc,
    b: input.gnd,
  } for Decoupling(u.vin)
  let c_out = Capacitor(value: >= 1µF prefer 10µF, v_rated: >= 1.5 * v_out, dielectric: X7R, package: cap_package) {
    a: output.vcc,
    b: output.gnd,
  } for Bulk(output.vcc)

  input.gnd ~ output.gnd
  u.v_dropout = v_dropout
  output.current_max = i_out_max

  assert input.voltage >= output.voltage + u.v_dropout
  assert c_in.v_rated >= input.voltage
  assert c_out.v_rated >= output.voltage
}
```

After:

```zap
/// A resistor. `value` carries the tolerance and the nominal (`10kΩ ± 1%`: `value.nominal` is `10kΩ`,
/// `value.tol` is `-1% .. 1%`).
component Resistor(
  symbol: Symbol = Resistor,
  package: Package = Unspecified,
  value: Resistance,
  /// Rated power at the rated ambient temperature.
  power_rated: Wattage,
  /// Temperature coefficient of the resistance (`<= 100ppm / 1K`).
  tcr: TemperatureCoefficient,
  v_rated: Voltage,
) title tr("part.resistor") {
  port a: Net title tr("pin.terminal")
  port b: Net title tr("pin.terminal")
}

component Ap2112k33(
  part: PartId = PartId {
    manufacturer: "Diodes Incorporated",
    mpn: "AP2112K-3.3TRG1",
    datasheet: "https://www.diodes.com/assets/Datasheets/AP2112.pdf",
    source: Datasheet,
  },
  package: Package = Sot23(5),
  /// ds "SOT25 suggested pad layout": Z 3.20, G 1.60, X 0.55 (Y 0.80).
  land: Land = Land { z: 3.2mm, g: 1.6mm, x: 0.55mm },
  pads: {Pin: PadId} = {vin: 1, gnd: 2, en: 3, vout: 5},
) title text("LDO 3.3 V, 600 mA", zh: "3.3 V 600 mA 低压差稳压器") {
  port vin: Net title tr("pin.vin")
  port vout: Net title tr("pin.vout")
  port gnd: Net title tr("pin.gnd")
  port en: Net title tr("pin.enable")

  require(vin, voltage: <= 6.5V, level: abs_max, because: "ds absolute maximum ratings, VCC")
  require(vin, voltage: 2.5V .. 6V, because: "ds recommended operating conditions")
  provide(vout, voltage: 3.3V ± 1.5%, current: <= 600mA, because: "ds features")
  vout.voltage = v_out

  out v_out: Voltage = 3.3V ± 1.5% because "ds electrical characteristics, output voltage accuracy"
  out i_out_max: Current = 600mA because "ds features; electrical characteristics, IOUT"
  /// Dropout at 600 mA.
  out v_dropout: Voltage = <= 400mV because "ds electrical characteristics, dropout at 600 mA, max"
  /// Quiescent current.
  out i_q: Current = <= 80µA because "ds electrical characteristics, ground current, max"
}

/// A linear regulator block from `input` to `output`, always enabled, with input and output capacitors.
module Ldo(
  /// The package of the regulator and of its two capacitors.
  package: Package = Unspecified,
  cap_package: Package = Unspecified,
  v_out: Voltage,
  i_out_max: Current,
  v_in_max: Voltage,
  /// Dropout at `i_out_max`. …
  v_dropout: Voltage = 50mV .. 1.5V,
) title tr("block.ldo") {
  port input: Power
  port output: Power

  let u = LdoPart(v_out: v_out, i_out_max: i_out_max, v_in_max: v_in_max, package: package) {
    vin: input.vcc, vout: output.vcc, gnd: input.gnd, en: input.vcc,
  }
  let c_in = Capacitor(value: >= 1µF prefer 10µF, v_rated: >= v_in_max, dielectric: X7R, package: cap_package) {
    a: input.vcc, b: input.gnd,
  }
  purpose(c_in, Decoupling(u.vin))
  let c_out = Capacitor(value: >= 1µF prefer 10µF, v_rated: >= 1.5 * v_out, dielectric: X7R, package: cap_package) {
    a: output.vcc, b: output.gnd,
  }
  purpose(c_out, Bulk(output.vcc))

  connect input.gnd, output.gnd
  u.v_dropout = v_dropout
  output.current_max = i_out_max

  assert input.voltage >= output.voltage + u.v_dropout
  assert c_in.v_rated >= input.voltage
  assert c_out.v_rated >= output.voltage
}
```

The datasheet values of a part become `out` declarations: they are what users read (`ldo.i_out_max`). `field`
stays for interfaces and connection kinds; `pads` is typed data, not a string to parse, and a second source is a component of its own, `component Ap2112k33TechPublic(..) for Ap2112k33` (@fence04).

=== A production run: contexts instead of `zap.toml` sections

Before (`examples/sensor-node/zap.toml` and `zap.lock`):

```toml
[package]
name = "sensor-node"

[target]
fab = "JlcpcbStandard2L"

# JLCPCB economic assembly: basic and preferred-extended parts load free, every other extended part costs a
# feeder loading fee per unique part (3.07 USD, JLCPCB's pricing on 2026-12-16).
[selection]
profile = "jlcpcb-economic"

[selection.profiles.jlcpcb-economic]
distributors = ["JLCPCB"]
fees = { "jlcpcb.library=extended" = 3.07 }
```

```toml
[designators]
"bar.led[0]" = "D1"
"bar.r[0]" = "R1"
```

After (`zap.toml` keeps only the package and the default context, @zaptoml; the rest is Zap):

```toml
default_context = "Proto"

[package]
name = "sensor-node"

[i18n]
source = "en"
```

```zap
// src/contexts.zap
use std::fab::{JlcpcbStandard2L, JlcpcbStandard4L}
use std::production::*
use std::supply::{project, shelf, jlcpcb, jlcpcb_private, generic}
use ./main::Main
use ./tag::SensorTag

context Default {
  root: Main()
  target: JlcpcbStandard2L
  language: en
  designators: Designators { print: scope(of: board, policy: path_order), assembly: same_as(print) }
}

/// Prototypes: JLCPCB makes and assembles the top side; the UART header is soldered by hand in the lab.
context Proto extends Default {
  quantity: 10 | 30
  libraries: [project, generic]
  supply: [shelf("lab-berlin"), jlcpcb_private("account-main"), jlcpcb]
  stages: [
    fab(Jlcpcb),
    smt(Jlcpcb, side: top, parts: all - [j_uart]),
    hand(InHouse, parts: [j_uart], stock: layers([shelf("lab-berlin")])),
  ]
  // JLCPCB economic assembly: every extended part outside the basic and preferred lists costs a loading fee
  // per unique part (3.07 USD, JLCPCB's pricing on 2026-12-16).
  selection: Selection { distributors: [Jlcpcb], fees: { "jlcpcb.library=extended": 3.07USD } }
}

/// The series: the Pro variant on four layers, against the released v2.3.
context Series extends Proto {
  root: Main(edition: Pro)
  target: JlcpcbStandard4L
  quantity: 1000 | 5000
  base: release("v2.3")
  allow: Sourcing
  language: zh                                    // assembly drawings and BOM for the Shenzhen line
}

/// Three nodes and three tags on one panel; the copper is released, the assembler numbers per panel.
context SeriesPanel extends Series {
  root: Panel(of: [Main(edition: Pro), SensorTag()], array: (2, 3))
  designators: Designators {
    print: scope(of: board, policy: locked),
    assembly: scope(of: panel, policy: prefix_board("{board}{copy}-{print}")),
  }
  transform Fiducial: (f) => f with { style: Ring(1mm) }                 // the assembler's fiducial style
}
```

```toml
# zap.lock/designators/Main.print.toml after (excerpt)
[pinned.items]
"bar.led[0]" = { asked = "D", result = "D1" }
"bar.r[0]" = { asked = "R", result = "R1" }

# zap.lock/designators/Panel.assembly.marks.toml after (excerpt)
[pinned.items]
"board[(0, 0)]" = { asked = "Main", result = "A1" }
"board[(1, 0)]" = { asked = "SensorTag", result = "B1" }
```

=== Translation modules and titles

Before: nothing is translatable. Pins and modules have names and doc comments only (`std/parts.zap`):

```text
component Tmp1075 {
  // … part, package, land, pads
  port pwr: Power { voltage: 1.7V .. 5.5V }
  port i2c: I2C { speed: <= 400kHz }
  port alert: Net
  port a0: Net
  port a1: Net
  port a2: Net
  // … specs
}
```

After: the part uses keys of the std vocabulary, std ships the English and Chinese tables, and a project adds
its own words:

```zap
component Tmp1075() title text("Temperature sensor, I2C", zh: "I2C 温度传感器") {
  port pwr: Power title tr("port.supply") { voltage: 1.7V .. 5.5V }
  port i2c: I2C { speed: <= 400kHz }                     // interface members are titled in std::iface
  port alert: Net title tr("pin.alert")
  port a0: Net title tr("pin.address", zh: "地址 A0")
  port a1: Net title tr("pin.address")
  port a2: Net title tr("pin.address")
  // … specs
}
```

```zap
// std/i18n/en.zap
translations En: en for std {
  field.voltage = "Voltage"
  field.current = "Current"
  pin.enable = "Enable"
  pin.alert = "Alert"
  pin.address = "Address"
  port.supply = "Supply"
  part.resistor = "Resistor"
  block.ldo = "Linear regulator"
  connect.unmatched = "{instance}: ports not connected: {ports}"
}

// std/i18n/zh.zap
translations Zh: zh for std {
  field.voltage = "电压"
  field.current = "电流"
  pin.enable = "使能"
  pin.alert = "报警"
  pin.address = "地址"
  port.supply = "电源"
  part.resistor = "电阻"
  block.ldo = "线性稳压器"
  connect.unmatched = "{instance}：端口未连接：{ports}"
}

// src/i18n/zh.zap (project): by source text, for titles written as plain strings
translations ZhProject: zh for project {
  "LED bar" = "LED 指示灯条"
  "Sensor node" = "传感器节点"
  "Status LED" = "状态指示"
}
```

=== Defaults, overrides and transforms

Before (`spec/corpus/overrides.zap`, case `ok`):

```text
component R1k = Resistor with { value: 1kΩ ± 1% }

component Main {
  port inp: [Net; 2]
  port out: [Net; 2]
  port aux: Net

  set Resistor(value: 4.7kΩ ± 5%)

  let ch: [Channel; 2] = Channel() { inp: inp[index], out: out[index] }
  let r = R1k() { a: aux, b: out[0] }
  let r2 = Resistor() { a: aux, b: out[1] }
  let t1 = TestPoint() { p: aux }
  let t2 = TestPoint() { p: aux }
  t1.p ~ t2.p

  override ch[1].r_fb { value: 12kΩ ± 0.1% }
  override ch[0].led = Diode(v_rrm: 50V)
  override ch[*].led { populated: false }
  override t1.p ~ t2.p: disconnect

  assert r.value in 0.98kΩ .. 1.02kΩ
  assert r2.value in 4.4kΩ .. 5kΩ
}
```

After, with a transform added (the before has none, since `show` does not exist yet):

```zap
module R1k = Resistor with { value: 1kΩ ± 1% }                // a derived module: a preset (@patches)

/// Every capacitor of a subtree rated for twice its voltage, and a 22 Ω series resistor at every signal port.
fn hardened(f: Fragment) -> Fragment {
  f.replace(Capacitor, (c) => c with { v_rated: >= 2 * c.v_applied })
   .insert_series(ports where is Signal, Resistor(value: 22Ω ± 5%))
}

module Main() {
  port inp: [Net; 2]
  port out: [Net; 2]
  port aux: Net

  default Resistor(value: 4.7kΩ ± 5%)

  let ch: [Channel; 2] = Channel() { inp: inp[index], out: out[index] }
  let r = R1k() { a: aux, b: out[0] }
  let r2 = Resistor() { a: aux, b: out[1] }
  let t1 = TestPoint() { p: aux }
  let t2 = TestPoint() { p: aux }
  connect t1.p, t2.p

  override ch[1].r_fb { value: 12kΩ ± 0.1% }
  override ch[0].led = Diode(v_rrm: 50V)
  override ch[*].led { fitted: false }
  override disconnect(t1.p, t2.p)

  transform instances where has_port(Power): (ic) => { ic; decouple(ic) }
  transform ch[*]: hardened

  assert r.value in 0.98kΩ .. 1.02kΩ
  assert r2.value in 4.4kΩ .. 5kΩ
}
```

`transform ch[*]: hardened` rewrites the output of both channels after elaboration; the decoupling capacitors
the first transform adds get derived paths (`ch[0].u#decouple.c[vdd]`) and are read-only in the UI. The
order of @patches decides the values: `r` keeps `1kΩ ± 1%` because the preset of `R1k` counts as the caller's
argument and beats the scope's `default`; `r2` takes the default; `ch[1].r_fb` takes the override. The two
`assert`s only check the settled values.

=== A check rule: ERC in Zap instead of Rust

Before (`crates/core/zap-check/src/run.rs`, the check `erc.range` and `erc.abs_max`, shortened):

```rust
fn range(&mut self, i: usize, field: &str, specs: &[&'a PinSpec]) {
    let Some(net) = self.net(i).copied() else { return };
    let requirements: Vec<&PinSpec> = specs
        .iter()
        .copied()
        .filter(|s| matches!(s.kind, SpecKind::Require { .. }))
        .collect();
    if requirements.is_empty() {
        return;
    }
    let Some(provided) = self.provided(i, field, specs) else {
        return;
    };
    for req in requirements {
        let SpecKind::Require { set, abs_max, .. } = &req.kind else {
            continue;
        };
        if provided.set.is_subset(set).unwrap_or(true) {
            continue;
        }
        let (span, path) = self.point_span(&req.point, req.span);
        let (code, message, label, hint) = if *abs_max {
            (
                codes::ABS_MAX,
                format!(
                    "`{}` has the absolute maximum {field} `{set}`, but its net `{}` carries `{}`",
                    req.point, net.name, provided.set
                ),
                "absolute maximum rating here",
                "beyond an absolute maximum the part is damaged: lower the source, or protect or replace the part",
            )
        } else {
            (
                codes::RANGE,
                format!(
                    "`{}` requires {field} `{set}`, but its net `{}` carries `{}`",
                    req.point, net.name, provided.set
                ),
                "required here",
                "change the source, or use a part whose range covers what the net carries",
            )
        };
        let mut d = Diagnostic::error(code, span, message)
            .with_label(req.span, guarded(label, req))
            .with_hint(hint)
            // … arguments, labels for every provider and every bound of the net's field
        self.push(d, Some(path), &req.point);
    }
}
```

After (`std/electrical/erc.zap`; the body of a `check` is code mode, @rulesinzap):

```zap
/// A pin's required range must contain what its net carries (`erc.range`); outside an absolute maximum
/// rating the part is damaged (`erc.abs_max`).
check Range for electrical {
  for n in nets, f in n.fields {
    let carried = provided(n, f)                       // the net's set, who provides it, and why
    for req in requirements(n, f) {
      if not (carried.set in req.set) {
        let code = if req.level == abs_max then "erc.abs_max" else "erc.range"
        finding(error, code,
          at: req.point,
          message: tr(code, point: req.point, field: f, required: req.set, net: n, carried: carried.set),
          labels: [(req, tr(code + ".here"))] + carried.by.map((p) => (p, tr("erc.provides", point: p.point, set: p.set))),
          hint: tr(code + ".hint"))
      }
    }
  }
}
```

```zap
// std/i18n/en.zap (excerpt)
translations En: en for std {
  erc.range = "`{point}` requires {field} `{required}`, but its net `{net}` carries `{carried}`"
  erc.range.here = "required here"
  erc.range.hint = "change the source, or use a part whose range covers what the net carries"
  erc.abs_max = "`{point}` has the absolute maximum {field} `{required}`, but its net `{net}` carries `{carried}`"
  erc.abs_max.here = "absolute maximum rating here"
  erc.abs_max.hint = "beyond an absolute maximum the part is damaged: lower the source, or protect or replace the part"
}
```

What changed: the rule is a std module a company can read, copy and extend; `nets`, `provided` and
`requirements` are queries of the core, so the rule re-runs only for nets whose fields changed; messages are
translation entries; `waive("erc.range", ..)` and lint levels work unchanged.

=== A footprint: Rust generator to a `package` with geometry values

Before (a Rust generator that is gone, shortened):

```rust
pub(crate) fn dims(kind: ChipKind, size: ChipSize) -> ChipDims {
    let (length, width, terminal, height) = match (kind, size) {
        (ChipKind::Resistor, ChipSize::I0201) => (Tol::pm(600, 30), Tol::pm(300, 30), Tol::um(100, 200), 230),
        (ChipKind::Resistor, ChipSize::I0402) => {
            (Tol::pm(1000, 50), Tol::pm(500, 50), Tol::um(150, 350), 350)
        }
        // … I0603 to I1206, and the capacitor rows
    };
    ChipDims { length, width, terminal, height: um(height) }
}

pub(crate) fn chip(kind: ChipKind, size: ChipSize, options: &Options) -> Footprint {
    let d = dims(kind, size);
    let leads = if size < ChipSize::I0603 { Leads::ChipSmall } else { Leads::Chip };
    let goals = Goals::of(leads, options.density);
    let l = options
        .land
        .unwrap_or_else(|| land(d.length, d.terminal, d.width, goals, options.process));
    let (c, len) = (l.center(), l.length());
    let pads = vec![
        smd("1", pt(Nm(-c.0), Nm::ZERO), (len, l.x), options),
        smd("2", pt(c, Nm::ZERO), (len, l.x), options),
    ];

    let (hl, hw, t) = (d.length.nominal().0 / 2, d.width.nominal().0 / 2, d.terminal.nominal().0);
    let height = options.height.unwrap_or(d.height);
    let mut body = Body3d::default();
    let core = if kind == ChipKind::Resistor { Material::Epoxy } else { Material::Ceramic };
    body.push(core, Solid::cuboid([Nm(-hl + t), Nm(-hw), Nm::ZERO], [Nm(hl - t), Nm(hw), height]));
    for sign in [-1, 1] {
        let (a, b) = (sign * (hl - t), sign * hl);
        body.push(Material::Metal, Solid::cuboid([Nm(a.min(b)), Nm(-hw), Nm::ZERO], [Nm(a.max(b)), Nm(hw), height]));
    }

    let (imperial, metric) = size.codes();
    let prefix = if kind == ChipKind::Resistor { "R" } else { "C" };
    finish(
        Draft {
            name: format!("{prefix}_{imperial}_{metric}Metric_{}", options.suffix()),
            pads,
            body_xy: Bounds::around(pt(Nm::ZERO, Nm::ZERO), Nm(hl), Nm(hw)),
            body,
            courtyard_excess: goals.courtyard,
            pin1_mark: false,
            pin_order: PinOrder::Sequential,
        },
        options,
    )
}
```

After (`std/package/chip.zap`):

```zap
/// Body length `L`, width `W`, termination length `T` and height of one chip, from typical datasheets
/// (Yageo RC for resistors, Murata GRM for capacitors).
struct ChipDims { length: Length, width: Length, terminal: Length, height: Length }

fn chip_dims(kind: ChipKind, size: ChipSize) -> ChipDims {
  match (kind, size) {
    (Resistor, I0201) => ChipDims { length: 0.6mm ± 0.03mm, width: 0.3mm ± 0.03mm, terminal: 0.1mm .. 0.2mm, height: 0.23mm },
    (Resistor, I0402) => ChipDims { length: 1.0mm ± 0.05mm, width: 0.5mm ± 0.05mm, terminal: 0.15mm .. 0.35mm, height: 0.35mm },
    // … I0603 to I1206, and the capacitor rows
  }
}

/// Two-terminal chips (resistors, capacitors, inductors, ferrites) by IPC-7351.
package Chip(
  kind: ChipKind,
  size: ChipSize,
  density: Density = Nominal,
  process: Process = Reflow,
  land: Option<Land> = None,
  height: Option<Length> = None,
) -> [layout, body] {
  let d = chip_dims(kind, size)
  let goals = ipc7351_goals(if size < I0603 then ChipSmall else Chip, density)
  let l = land.or(ipc7351_land(d.length, d.terminal, d.width, goals, process))
  let p1 = pad("1", shape: rect(l.length, l.x), at: (-l.center, 0mm))
  let p2 = pad("2", shape: rect(l.length, l.x), at: (l.center, 0mm))

  let hl = d.length.nominal / 2
  let hw = d.width.nominal / 2
  let t = d.terminal.nominal
  let h = height.or(d.height)
  let core = body(cuboid(from: (-hl + t, -hw, 0mm), to: (hl - t, hw, h)), material: if kind == Resistor then Epoxy else Ceramic)
  let end1 = body(cuboid(from: (-hl, -hw, 0mm), to: (-hl + t, hw, h)), material: Metal)
  let end2 = body(cuboid(from: (hl - t, -hw, 0mm), to: (hl, hw, h)), material: Metal)

  finish(
    name: "{if kind == Resistor then "R" else "C"}_{size.imperial}_{size.metric}Metric_{density.suffix}",
    pads: [p1, p2],
    body_xy: rect(2 * hl, 2 * hw),
    courtyard_excess: goals.courtyard,
    pin1_mark: false,
  )
}
```

What changed: the table is data with units and exact tolerances (`0.6mm ± 0.03mm` instead of
`Tol::pm(600, 30)` in micrometres); pads, bodies and the courtyard are geometry values and fact calls; the
IPC-7351 tables and `finish` (silkscreen, assembly outline, courtyard) are std functions; a user can read and
copy the footprint. Until it is deleted, the Rust generator is the oracle: the golden hashes of every family
member must match (@geomvalue).

`p1` and `p2` are emitted at their `let`; passing them to `finish` does not emit them again (@facts).
