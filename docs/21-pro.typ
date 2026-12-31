#import "lib.typ": *

= Professional depth: the gaps to Altium <pro>

What a professional tool needs beyond the core, and how it is built on the design of @next and @corerebuild (std calls returning
facts, contexts, pinned results, rules in Zap, geometry as values). @gap says per feature what is there.

#decision[Engines before surfaces][Each of these splits into a *pure engine* (router, impedance models, stackup model, STEP writer) that
knows nothing of the language, and a *surface* (facts, check modules, write-back, UI).]

== Interactive routing <proroute>

*Engine.* A geometric router in `zap-solvers::route::interactive`, separate from the grid router:

- *Model.* Copper as segments, arcs and vias with exact nanometre coordinates and a clearance callback
  `clearance(a, b, layer) -> Nm` supplied by the rule engine, so net classes, diff-pair gaps and
  region-specific rules (rigid against flex) come from one place. A spatial index per layer.
- *Modes.* Walkaround (the head follows the pointer and goes around obstacles, shortest of the two
  sides), push-and-shove (neighbours are pushed, recursively, with a bounded depth; vias are pushed as
  whole; a failed shove falls back to walkaround), highlight-collisions (no avoidance, conflicts shown),
  and hug (the new line follows an obstacle's contour at clearance).
- *Gloss.* After each commit, the changed traces are smoothed: corner cutting to 45°, removing loops, merging
  collinear segments, without moving fixed points. The same optimizer runs on demand over a selection.
- *Multi-trace.* A bus or a diff pair is routed as a bundle: one head per member with their gaps, the pair
  coupled with uncoupled length limits.
- *Spring-back.* A shove is computed from the state at the start of the drag, not from the previous frame,
  so moving the pointer back restores the neighbours exactly.
- *Length tuning.* Meanders of three shapes (trombone, accordion, sawtooth) with amplitude, spacing
  and corner style; single traces, pair skew (on the shorter member), and group matching. The target comes
  from the rules (@prosi), so the tool shows "+1.20 mm of 42.00 ± 0.10 mm" while dragging.
- *Budget.* 16 ms per pointer move on the sensor node and on a 500-net, 6-layer reference board
  (`zap-bench`), single thread, deterministic for the same inputs.

*Surface.* What is written is the tracks' own nodes in the 0.4 track form (@trackstorage), never the shove history:

```zap
// main.pcb.zap, after routing by hand and shoving a neighbour
let usb = track([j_usb.pin[Dp1], mcu.usb.p], width: 0.2mm, path: [
  node(id: "n1", at: (31.2mm, 14.0mm)), node(id: "esd", at: esd.io1),
  node(id: "n2", at: (33.8mm, 14.0mm)), via(id: "v1", at: (35.0mm, 15.2mm), span: (top, bottom)),
])
let i2c_sda = track([r_sda.b, sensor.i2c.sda], path: [
  node(id: "n1", at: (41.0mm, 22.4mm)), node(id: "n2", at: (44.5mm, 22.4mm)),   // was auto; the shove wrote it
])
tune(usb, to: 42mm ± 0.1mm, style: trombone(amplitude: 0.6mm, spacing: 0.3mm))
```

- *Write-back.* `SetTrackPath` (new in `zap-ops`) replaces the items between two ids of each changed track;
  ids outside the changed stretch, modes and relations survive. All tracks of a drag are one transaction (one
  undo step, one file change, @nextfs). The `iroute` note found that 0.3 node edits cannot remove or reorder
  nodes; ids instead of positions remove that limit.
- *Automatic copper* (decided). `auto` spans are obstacles. If a shove has to move them, it writes them as
  hand nodes in the same transaction, shown as a proposal before the drag ends, so automatic copper never
  changes silently and the routing solver never moves it again.
- *Source, not pinned.* Interactive routes are source constants (@solverrule), not solver results: the batch
  router treats them as fixed obstacles and never moves them, and `--fresh` leaves them alone.
- *Pads that move.* If a pad a stated track ends on moves (selection changed the footprint), the end follows,
  the nodes stay, and `route.rework` lists the track; under a change class narrower than `Geometry` the
  footprint change is refused (@trackstorage).
- *Online DRC while dragging.* The preview copper goes through the same `check` query as a commit, restricted
  to the changed copper and its neighbours (incremental, @querycore); markers appear on the head within the
  frame budget. Rules that need the whole net (length, stubs) run on release.
- *Where it runs* (decided). The engine runs in the editor server behind a protocol query (`RouteDrag`), never in
  `zap-ui`, which keeps the layer rule; the web client gets the same preview.
- *UI.* Tools route, multi-route, drag, tune and gloss in the board toolbar (@nextviews); a mode
  switch (walkaround, shove, highlight); width and via from the rules with a quick override; layer change by
  key with the via chosen from the legal spans (@prostack).

== High-speed and signal integrity <prosi>

*Fields.* Fields exist (`impedance`, `rise_time` on nets, `z_diff` on `DiffPair`,
`std::spec::usb2_data`), the meaning `HighSpeed`, a stackup with thickness but no dielectric constant, one
global `RouteRules`, pair skew against a fixed tolerance. No rule reads impedance.

*Engine.* `zap-solvers::pcb::si` (the PCB domain module of the solver crate; the geometry kernel stays medium-neutral, @domains), pure: closed-form impedance models (microstrip, embedded and asymmetric
stripline, coplanar waveguide with ground, edge-coupled microstrip and stripline in even and odd mode),
inverse solving for width and gap by bracketing, effective permittivity and delay per length, and a 2D
finite-difference Laplace solver used as the test oracle and for cross-sections the closed forms do not
cover. Materials carry `er` and `loss_tangent` as tables over frequency (`zap-geom::stack`, @prostack).
Closed-form accuracy is a few percent; the solver documents its error band per model and the rule uses the
band (an impedance is an interval, as every number is, @exactnumbers).

*Rules*, all as `check` modules with design queries (@rulesinzap); Rust only for geometry predicates:

```zap
// std::si (excerpt)
let usb_pair = impedance_profile(diff: 90Ω ± 10%, on: [top, bottom], reference: gnd)   // width, gap per layer
route(usb, profile: usb_pair)

xsignal(usb_dp_full, from: j_usb.pin[Dp], to: mcu.usb_dp)        // through esd and series parts by meanings
match_length(group: [ddr.dq[0..8], ddr.dqs], within: 0.5mm)      // bus matching across the xsignals
max_length(usb, 150mm)
max_delay(clk, 1.2ns)
max_vias(usb, 2)
```

- *Impedance profiles.* `impedance_profile(..)` asks the engine for width and gap per signal layer of the
  stackup in force (the board's or the region's, @layernames) and returns them as a value; `route` and the
  interactive router use it. It is a derived query, not a solver (@solverrule): a stackup change recomputes
  the widths, the routing solver's input hash changes (@runclass), and the change shows in the diff.
- *xSignals.* An xSignal is a path query over the realization graph (@domains): conductors (track spans,
  vias, connector contacts, wires, cable cores) and parts whose meaning says "pass-through" (resistors,
  capacitors, ESD arrays, connectors between boards). The same query serves one board, a cable between two
  boards and a cabinet wire run, so length and delay rules span parts and boards; each conductor adds length
  and delay with its medium's propagation model.
- *Length and delay.* Per net, per xSignal, per group; delay from the layer's effective permittivity, vias
  counted with their barrel length. Results feed the tuning tool.
- *Return path.* Geometry predicate: a high-speed segment must lie over its reference plane, with a margin,
  and must not cross a split or a void; a layer change needs a return via (or stitching capacitor between
  different reference nets) within a distance. Findings point at the crossing.
- *Crosstalk.* Parallel run length against gap per layer pair, as a table rule (`max_parallel(aggressor:
  HighSpeed, length: 10mm, gap: < 3 * width)`), not a field solve; coupled noise estimates are a later step.
- *PDN.* Rule level only: decoupling distance per supply pin (already a purpose, @nextsamples), via count
  and size per supply pin, plane coverage under a part, plane necking width. Target impedance over frequency
  needs simulation and goes to @prosim as an advisory test.
- *Fields stay fields.* `rise_time` decides what is high-speed (meaning `HighSpeed`); rules apply to that
  meaning by default, so a slow design pays nothing.

== Stackup variety <prostack>

*Before.* `Stackup` is ordered physical layers from the fab profile, vias always
through, zones on inner layers already work (the basis for split planes), `ViaRule` knows through or not.

*Model*, in `zap-geom::stack`, pure:

- *Lamination.* Cores, prepregs and build-up layers, with the sequential lamination steps; `legal_spans()`
  derives which via spans a stackup can make (through, blind, buried, micro, stacked or staggered micro).
- *Via styles.* `kind` (through, blind, buried, micro), `fill` (unfilled, filled, capped), `tent` (open,
  tented, plugged), found `in_pad` by the rules, `backdrill(to: layer, stub: max)`. The kind follows from the span; micro is
  explicit (laser drilled).
- *Fab capability.* Fab profiles gain HDI limits (micro-via drill and pad, aspect ratio, stacking allowed,
  via-in-pad filled and capped, backdrill depth tolerance) and flex limits (bend radius per layer count,
  coverlay openings, stiffeners). Values without a source stay marked unverified.
- *Regions.* A board is regions, each with its own stackup and kind (rigid, flex), stiffeners per region;
  bend lines with radius and angle. Copper on a layer a region does not have is an error. Layer maps between
  regions, bend frames for parts on flex, and fold states are defined in @layernames.
- *Materials.* `er`, `loss_tangent`, thickness tolerance, shared with the SI engine.

*Surface*: stackups are values owned by the board, which declares the ones it supports; a context only selects one through the root (@layernames). Layers are named by role (`top`, `inner(n)`, `bottom`):

```zap
// main.zap
enum MainStack { RigidFlex, Rigid }           // the stackups this board supports
board Main(stack: MainStack = RigidFlex) {
  let rigid = match stack {
    RigidFlex => RigidFlex6(finish: Enig),   // 1+4+1 around a flexible core between L3 and L4
    Rigid     => Hdi6(),                     // 1+4+1 on FR4, for the first bring-up
  }
}

// main.pcb.zap
stackup_region(rigid, area: rect(60mm, 40mm, at: (30mm, 20mm)))
// A tail continues the copper on the flexible core of the rigid part; a core of FR4 ends at its edge.
let flex = stackup_region(Flex2(), area: rect(35mm, 10mm, at: (77.5mm, 20mm)), layers: {"L1": "L3", "L2": "L4"},
  stiffeners: [Stiffener { area: rect(8mm, 10mm, at: (91mm, 20mm)), thickness: 0.3mm }])
let elbow = bend(from: (72mm, 15mm), to: (72mm, 25mm), radius: 2mm, angle: 90deg)
fold_state("inserted", angles: {"elbow": 45deg})
let gnd_split = zone(gnd, on: inner(1), area: left_half)                  // split planes are zones
let v3_split = zone(v3, on: inner(1), area: right_half)
let a0 = track([mcu.a0, ddr.a0], path: [
  via(id: "v1", at: (12.1mm, 8.0mm), span: (top, inner(1)), kind: micro, fill: capped), auto(),
])
route(all, vias: [through, micro], clearance: 0.1mm)
```

- *Router.* Layer changes map to the smallest legal span; the via list of `route` restricts what the
  automatic router may use; the interactive router offers only legal spans.
- *Rules* (check modules): illegal span, aspect ratio, micro-via stacking and staggering, annular ring per
  kind, via-in-pad without fill, backdrill stub, copper outside a region's layers, vias and pads in a bend
  zone, split-plane crossings (shared with the return-path rule).
- *Outputs.* Excellon per drill pair and backdrill files, X2 `.FileFunction` per span, KiCad via types in
  import and export, the stackup table for the fab drawing, a bent 3D view and STEP.
- *Example.* `examples/hdi-flex`: six layers with microvias around a flexible core, a bent tail with the sensor, DRC
  clean in both of its stackups; its drill files are in the golden corpus (`spec/boards/hdi-flex`).

== Mechanics <promech>

*STEP export.* `zap_io::step` is a writer of our own without third-party
dependencies (it builds for wasm) and `zap export --step [FILE] [--step-schema ap214|ap242]` writes exact
solids, the board as its outline extruded to the stackup thickness with drills and cut-outs removed, one
product per distinct part body and one instance per placed part, colours per solid, byte-identical for the same
board; Open CASCADE reads the sensor node's file as 134 valid solids. The board body comes from the `board_outline` value
and the region stackups, holes and cut-outs from geometry values, rigid-flex bent along its bend lines (and
flat as an option). AP214 with colours per body; AP242 with the assembly structure (board, parts as
instances of one product each, so a hundred 0402s are one shape). Checked by re-reading with Open CASCADE
(`tools/step_check.py`) in CI, out of process.

*STEP import.* Part bodies and enclosures as values: `body(step("models/usb_c.step"), at: .., rot:
..)` on a `package`. `tilt: (x, y)` before `rot` reaches the other orientations. Enclosures are module instances
(`let case = Enclosure(step("mech/case.step"))`) in
the device or board module, with anchors for standoffs; a bought enclosure is a `component` with a BOM line,
and a context only selects between enclosures through a root parameter. Reading
STEP needs a B-rep kernel. OpenCascade runs out of process behind a `CadKernel` port (the same
pattern as the simulator port), converting to a tessellated mesh plus the planar faces Zap needs; the mesh is
cached per file hash. Built, with the STEP export of imported
bodies and a panel of the editor that lays a file on a part and steps through the placements that fit
. `--context` chooses the context on the command line. A pure-Rust reader is on the radar but no candidate is known to read real vendor files
reliably (unverified). An alignment helper snaps an imported body to the footprint by pins or by the seating
plane.

*Collision.* A check module: parts against parts, parts against the enclosure, height keep-ins
(`keepin(area, height:)` facts), with clearance (`clearance(a, b, min:)` in a mech file), in every fold state the board names (@layernames); bounding volumes first, then exact mesh distance. Findings point at both bodies in the
3D view and at the part in the board view.

*MCAD exchange.* IDX (ProSTEP EDMD) for outline, holes, keep-outs and component placement both ways,
with incremental proposals: a change from the mechanical side arrives as a proposal on the `board_outline`
and `place` facts, accepted or rejected like a disk conflict (@nextfs). The baseline is a file in the project
(`mech/board.idx`) that `import_shape` and `import_placement` read: incoming changes replace that file
through the disk-conflict path, outgoing ones are written from the facts, and facts not backed by the file (a
stated `place` with coordinates) receive proposals as call edits. IDF 3.0 both ways for older tools. Built:
`zap export --idx [FILE] [--since FILE]` and `--idf`, `zap import idx FILE`, the command `design.import_board` of the editor,
MCP and HTTP, and the request `Exchange` of a session behind them, which makes one proposal of a message
. No mechanical tool has read or written our files yet: they are
checked against the schema only.

== Layout comfort <prolayout>



- *Teardrops, via fences, stitching.* Derived queries, not solvers (@solverrule): `teardrops(all,
  style: curved)` derives shapes, `via_fence(usb, net: gnd, pitch: 1mm, offset: 1mm)` derives vias around a
  track, and stitching is a via per point of a clipped lattice, `stitching(gnd, at: grid(pitch: (3mm, 3mm),
  extent: area).clip(area - hole), clearance: 0.4mm)`, which gives way to all other copper (@nextpatterns).
  Along a closed curve it is a shield. Lattice points keep the vias stable: adding a track removes only
  the keys under it, and nothing is pinned. Clipping by solved copper is allowed because these are constructed
  vias, not instances (@nextpatterns, risk).
- *Rooms and multi-channel.* A room is `room(module, area?)`, a placement and rule scope (not a zone,
  which is copper; @layernames). A channel's layout lives in its module; the copies are a lattice pattern of
  the module (`place(channels, at: axis(n: 8, pitch: 12mm))`), mirrored where the pose says `mirror: y`. When the layout was done at the parent level, the refactoring
  "move to module" moves the place and track facts of `channels[0]` into `Channel` with paths made relative. A
  copy that deviates is an `override` at its path; there is no "linked copy" state and nothing is pinned to an
  original. *Built:* without an `area` a room is the rectangle around the parts of its subject. The placer keeps
  the parts of others out of it, on the sides where the subject has parts, and `layout.room` reports what lies wrong all
  the same (spec 12.5). The scope of rules is the module itself: what its own layout states holds in every copy, so a room
  has no rules of its own. An area that follows from where parts lie, `x.courtyard` and `fits(..)`, stands in every relation.
  The router and the placer start the copies of a module from the wires and places of the first one, so equal channels
  come out equal; what is pinned already stays. With these every fact of std has a reader, and `fact.not_used_yet` is gone. "Move to module" is the operation `MoveToModule` and the command
  `board.move_to_module`. It is refused where it would move a stated place. From then on a part dragged, turned or typed
  into place in any copy (`SetPlacement` on `Main.ch[1].r`, in the frame of the board) changes the layout of the module,
  and all copies follow. Where the user of the module places the parts of a copy, or an `override` holds the place, it is
  changed there. The same holds for an alignment, a row or a `near` between parts of one copy (`SetLayout`): it is stated in
  the module, its axis and order turned as the copy is. One between two copies moves a part of one of them alone, by an
  `override`, and the editor says so. Parts without a place wait in a grid in the frame of their placed
  block. The area of a room is drawn dashed with its name, on the layer "Rooms".
- *Pin and gate swap with back-annotation.* Parts declare swap groups (equivalent pins of a
  connector or an FPGA bank, equal gates of a quad op-amp) as data. The pin-swap solver proposes swaps (an
    interactive solver, @solverrule); nothing is pinned. Accepting a swap edits the source's port block
    (`connect`), so the schematic follows and the router reads the swapped pins from the source:
    back-annotation is just a source edit with provenance (@nextsource), shown in the diff. *Built:* `swappable(ch)`
    in a component, or in a design for a part whose order it chose (`swappable(j.pin)`, spec 9.5). `zap_solvers::board::swap`
    finds the assignment with the shortest connections from the places of the parts: exact, all copies of a module together,
    nets with a pour left out. The query `swaps` answers with the lengths before and after and the operations that accept it;
    in the editor "Swap Pins or Gates" in the menu of a part shows them. `SwapPins` trades the values in the port block and
    the names in the other statements of the module. It builds the design again and is refused unless exactly the pins of the
    two members have changed their nets.
- *Dimensions and measure.* `dimension(a, b, offset: ..)` facts in `.pcb.zap` (linear, angular,
  radial, ordinate), drawn in the board view and used by the fab drawing; a measure tool that does not write. *Built
 :* `dimension(a, b, along: x, offset: 3mm)`, `angle_dimension(at, a, b)`, `radius_dimension(of)`,
  `diameter_dimension(of)` and `ordinate_dimension(point, along: x, from: ..)` (spec 12.5). The value is never stated: it
  is measured on the finished board, so a dimension cannot disagree with it; a stated size is a rule or a sketch. One
  drawing of them (`zap_geom::board::dimension`) serves the board view, `zap view` and the data set of the documents, whose
  `board/outline.svg` adds width and height of the board where no dimension says them. A dimension leads to its statement
  like everything else drawn. The *measure tool* (key `h`, command `view.measure`, on the schematic, the board and pictures of
  either) takes corners, centers, edges and circles: one feature says its own size (length, radius and diameter), two
  their distance, along both axes and between the edges too, and the angle of two edges. The second click pins the
  measurement, as many as wanted; Escape takes back the first feature, then the pinned ones, then the tool. The state is
  the client's alone (`zap_client::measure`), it sends nothing and a reader has the tool too.
- *Layer sets, single-layer mode, online DRC.* Named layer sets per view, a single-layer mode that
  dims the others, and the DRC overlay for every edit tool, not only routing. *Built:* the sheets, the board and the
  images of files each have their own layers shown and their own named sets (`zap_client::layers`). A set keeps the names of the
  layers it leaves out, so it outlives a change of the stackup, and for the board the copper layer shown alone; the sets lie
  in `.zap/workbench.json` with the rest of the window. The layers panel lists the layers of the canvas used last, its sets and
  the switch of the single-layer mode; the commands are `board.single_layer` (`shift-s`), `view.layer_set` (`shift-l`),
  `view.save_layer_set`, `view.remove_layer_set` and `view.show_layers`, which an agent runs for a person too. The
  single-layer mode shows the copper layer worked on in front, dims the others, and nobody takes hold of dimmed copper;
  outline, holes, open connections, findings and what a tool draws stay bright. In 3D it does nothing. The overlay is one for
  all tools (`zap_client::layout::overlay`): dragging parts and corners of tracks, drawing a zone and `near` send the
  operations they would write as a dry run, one question at a time, and the canvas frames what the rules find that they do not
  find now. The routing tools show what their preview says in the same way. What was said of another place is not shown. The
  server lays the board out for each question, beside the session, so the overlay trails the pointer by the time that takes.
  A zone is judged for the net selected, else for `gnd` where the board has it, as its prompt suggests, and not at
  all without either.

== Schematic comfort and schematic documents <proschem>

The schematic in Zap is an infinite canvas per module; it has no paper pages. Paging, frames, title blocks
and page cross-references belong to documents (@nexttypst), not to the editor.

*Editor side.*

- *Symbol styles.* IEC and ANSI symbols for the std parts, the style chosen by a `default` in a context
  or module (`default Symbol(style: iec)`, @nextrules). The statement speaks of the type `Symbol` and not of a module, so
  that one line reaches every part, also those a project declares itself. Both styles have their pins at the same
  places: a context that switches the style leaves every sheet as it is arranged and pinned. `schematic.symbol_style`
  (key S, palette, agents) changes the statement that decides: that of the context in force, else of the root module.
- *Find similar and bulk edit.* Select by kind, parameter, meaning or footprint ("all 0402
  capacitors of 100 nF in this module"), edit a field for all of them in one transaction; the edit writes the
  call arguments where each value is stated and reports values that come from a `default`. `query.similar` finds the
    parts and says for each where it has the value from; `set_arguments` writes one value for all of them. A value that
    a block only hands on is written at the call of the block; one that is calculated stays and is reported like a
    default, and so is every other part that the same statement changes. In the editor these are Shift-F and Shift-E.
- *Quality on large designs.* Metrics for the arranger (wire crossings, wire length, labels per area,
  signal-flow direction, distance of purposes to their pins) over a corpus of large designs in `zap-bench`;
  the arranger is tuned against them and the metrics are a test, so a change that makes large schematics
  worse fails. Done: `zap_scene::schematic::Measures` are the numbers of a sheet; `cargo bench -p zap --bench phases`
  prints them for its designs, and `crates/app/zap/tests/sheets.rs` holds these, the examples and three KiCad projects to
  what is reached. A unit with crossings is laid out in other orders of its columns, and the one that
  reads best stays (`zap-solvers/src/schematic/order.rs`).

*Document side*, in the `zap-doc` Typst package and the export:

- *Export.* One SVG per module canvas (no pages) plus `anchors.json`: for every net label and port tab its
  position, net and the other places the net appears.
- *Paging.* `zap-doc` tiles a module's canvas onto pages: automatically (fit to the page size, cut along
  gaps between groups, never through a symbol) or by named regions given in the document; one module per page
  by default, large ones split.
- *Cross-references.* Computed in Typst from the anchors and the final paging: "→ 3/B4" at a net label
  whose net continues on page 3 in zone B4, and the reverse; port tabs of a sheet symbol refer to the
  page of the module.
- *Frames and title blocks.* Templates (`zap-doc:frame`, `zap-doc:title-block`) with zones, revision,
  approvals and the project's data; company templates are ordinary Typst packages.
- *PDF.* Bookmarks per module and page, links from cross-references, and click-to-source spans kept.

*Built:* the template `schematic` and, in the package, `schematic-sheets`, `net-references`, `frame`,
`title-block`, `sheet-area` and `zone` (`typst/zap-doc/sheets.typ`).

- `anchors.json` has per canvas its symbols (`part`, `block`, `port`) with box, pins and nets, the labels with the box of
  their text, the wires, and the boxes no cut may go through. It does not say where else a net is: that follows from the nets, and
  only the document knows its sheets.
- A canvas that would be drawn smaller than `least` (80 %) is cut along gaps, in the direction that is tighter; where there is no
  gap it is drawn as small as it must be, for no cut goes through a symbol. The canvases have no gaps to speak of around a large chip,
  so on A4 the main sheet of the sensor node stays whole at 69 %; `paper: "a3"` shows everything on one at 91 %.
- `regions: (Main: (("Supply", ("ldo", "c_in")), ..))` names sheets by their parts, not by coordinates, which move with every
  edit. A sheet shows the box around them. Symbols that only reach into it are left out and wires go on through their place. What is
  on no sheet is named in red beside the title block.
- A reference is `→ 3/B4`, the page a reader sees and its zone, at labels, at ports from inside to every symbol of the
  module and back, and at the end of every wire that a cut goes through. Supply and ground symbols have none, they are everywhere;
  `net-references` lists those that ports carry. Typst refuses a link to a place that is not there, so a document that
  compiles has no dead reference.
- The title block takes `revision` and `approvals` as arguments: a release does not fill them yet. A company passes its
  own function as `block`.

*Removal in 0.4.* The 0.3 `sheet name { .. }` statement in `.sch.zap` (pages with off-page tags,
`zap view --page`) is deleted with the other old forms at the cutover; "sheet" in 0.4 only names a module's
canvas and its sheet symbol (@nextsheet). Off-page tags become ordinary net labels, which the document
turns into cross-references.

== Simulation <prosim>

Simulation is a test facet behind a simulator port; ngspice runs out of process.

- *Models via meanings and parts.* A part carries its model: a manufacturer SPICE model (file plus
  pin map), a std model from its meaning (resistor, capacitor with ESR and ESL, diode, LDO behavioural), or
  none, which makes a test that needs it fail with "no model". Models are sources with provenance and a
  licence, like library data (@prolibs). A test runs against the instance's model as resolved in its
  context: the selected part's model if there is one, else the meaning's std model with the requirement's
  bounds; under `test(per_alternate: true)` it runs for each verified alternate. A model's pin map is checked
  against the component's ports (`model.pins`).
- *Monte Carlo and worst case.* Tolerances come from the values' bounds (`4.7kΩ ± 5%` is a
  distribution or an interval): worst case evaluates corners only for the parameters the assertion is
  sensitive to (a first-order sensitivity pass picks them, at most 2^k corners with k stated), the rest stand together
  at the ends where each makes the value worse; Monte Carlo samples with a seed stated in the test, so results are reproducible and cached like any
  test result (a derived query, not a pinned result). Sweeps over contexts (temperature, supply) are `test` parameters.
- *UI.* Probes placed on nets in the schematic, a waveform viewer, results in the test panel with the
  test's assertions marked on the curves, beside the nominal curve those of the worst corner and the range of the samples
  (built: @testing, "In the workflow"). Open: frequency responses, currents.

```zap
test LdoStartup for Main {
  let r = transient(stop: 2ms, step: 1µs, supply: ramp(vbus, from: 0V, to: 5V, in: 100µs))
  assert r.v(v3).settled(within: 1%, by: 1ms)
  assert worst_case(r.v(v3).max) <= 3.465V                    // corners of every tolerance
}
```

== Variants <provariants>

Variants are contexts (@nextctx); there is no separate variant mechanism.

- *DNP and value variants.* A context marks parts not fitted and overrides values with patches on its
  root, paths relative to the root: `override bar { fitted: false }`, `override r_sda { value: 2.2kΩ }` in the
  context body. What "not fitted" means for netlist, copper, checks, BOM, placement and simulation is the table
  in @notfitted. The design query sees the variant; checks run per variant (an omitted pull-up is an ERC
  finding in the variant that omits it).
- *Variant-aware outputs.* BOM, placement files, fab and assembly drawings per variant (DNP marked
  in the drawing, not removed from copper), designators per variant, and the graphical diff
  between two variants.

== Release and revisions <prorelease>

- *Lifecycle.* Three separate ladders (@ladders): `maturity(draft | released | obsolete)` stated on
  parts and designs, `verification` from library provenance and `market` from the supply snapshot and the
  datasheet; a context with `release: true` takes nothing that is a draft, unchecked or obsolete, and says what nobody
  states; `where_used` (`zap q where_used`, MCP) lists across the project and its dependencies (@nextdeps)
  which designs use a part, in which context.
- *Release tags with approvals.* `zap release v2.3 --context Series` builds the last commit if the context is
  ready, commits a manifest (checksums of sources, lock, dependencies, toolchain and outputs) and makes a Git tag;
  `--verify` builds the tag again and compares. Approvals are signed trailers by the roles in `[approvers]` of `zap.toml`, and
  the tag waits for them. Nothing is pushed. The release is the `base` for change classes (@nextctx). Section 10.9 of the
  specification has the rules. Not built: the title block does not name the release yet.
- *Revision history in a hub* would come only if the postponed hub is built (@hub); nothing here depends on it.

== Libraries from outside <prolibs>

The terms of the four sources of symbols and footprints were read again on 28
December 2026: only KiCad's let a program fetch. SnapMagic and Ultra Librarian forbid it, EasyEDA's page answers programs
with 403 and counts as forbidding it. `zap library sources` shows the record, which is data (`zap_solvers::library::SOURCES`).

- *`LibrarySource` port.* An index to search, `fetch(id) -> Files`, `licence`, `terms`; the adapters are KiCad's
  official libraries and a folder with files in KiCad's format. A part becomes modules of a package inside the project,
  `lib/<source>/` with its own `zap.toml`, which is a path dependency: it is committed with the project, the lock has its
  hash, a change of it is `deps.changed`, and the licence of the library lies in it. A hidden cache was the first plan, but
  hidden folders are no part of a project, and nothing in them could be imported. Provenance is a std fact in each module,
  `provenance(source: "kicad", id: "Package_SO:SOIC-8", url:, licence:, fetched:, hash:, status: imported)`, so it survives
  copying a part elsewhere. The status is the `verification` ladder (@ladders): `imported`, `checked` (every pin has a pad and
  every pad a pin, which `zap library add` compares), `verified` (a human confirmed it; a source edit with name and date).
  A release takes nothing that is `imported`.
- *Imported data becomes 0.4 source.* A symbol becomes a `component` and, where KiCad draws more than a box, a `symbol`
  module; a footprint a `package` with its 3D model as `body`. Meanings are guessed from pin types and marked as guesses, and
  the component says `limits(unknown)`, which `zap check` tells and `zap ready` refuses (@ladders). Taking a part over again changes nothing, and a module that somebody
  edited stays as it is.
- *Parts of ZapSourcing (`docs/parts/22-designer.typ`).* `zs library` writes every part it knows as Zap source into `$ZS_HOME/library` (or `--out DIR`),
  with an index; `--source zapsourcing` searches and takes from there, and the parts view shows it beside KiCad's. Such a part has its
  limits, each with the page and the words of the datasheet, the generator of std where that draws the outline, a symbol of std, and for
  a linear regulator or a diode the fact of `std::model` that the rules judge parts of std by. What sources disagree on, or what one weak source alone states, is named
  in a comment and not stated. A module of the same name that is another part ends `zap library add` with `cli.library_taken`.
  `--update` replaces a module that somebody edited. The parts of `std::parts` stay in std: a person has read them against their datasheets, so the search names that component and `add` refuses a second one. The licences forbid passing the texts on, so this library stays on the
  machine it was made on.
- *Layering.* The package of a source is a layer of the definitions stack, below `project` and above `generic`
  (@nextlibs); a project part overrides an imported one with a lint when pins disagree. Shelf, private and
  distributor layers belong to the separate supply stack.
- *KiCad's whole library.* A part is converted when somebody takes it, not in advance: the release this `zap` reads
  lies in the user's cache as KiCad has it, with an index of its 22 834 parts and 15 472 land patterns, and `lib/kicad/` of a
  project has only what it uses. That every part converts is held by `tools/library_check.py`: `convert` takes the whole library
  over and runs `zap check` on every module, `render` and `symbols` draw samples by Zap and by KiCad and compare the shapes.
  Every part converts and is checked without an error, FPGAs with 1924 pins too: `erc.domain_crossing` once looked at all pins
  of a part again on every net (3 320 604 steps for the largest, now 22 572 of the 1 000 000 a check has).
  Licence: CC-BY-SA 4.0 with an exception for designs (verified), so designs are free, while redistributed library
  copies keep the licence and attribution: the cache carries both, and Zap does not ship converted copies in
  its binaries.
  - A land pattern keeps the openings KiCad gives it: the mask and paste of a pad, windows of the stencil and openings beside
    a pad are `marking(paste(near), ..)` and `marking(mask(near), ..)`, a pad with a hole or in pieces is several pads of
    one number. In a sample of 400, 394 were equal on every layer, and each of the other 6 names its loss.
  - Left out, and said so by `zap library add`: texts in drawings, copper that is no pad (net ties, antennas), zones, edges of the
    board inside a part. A symbol of several units stays one box with all pins, because its units have no places of their own
    here yet. A symbol with a drawing keeps its lines, the circles of inverted pins and the wedges of clocks: in two
    samples of 600 parts, 138 of 138 and 145 of 149 drawings were equal. Of the other four one has two supply pins of one
    name, which are one pin here, and three have a dot or a rectangle without a width, which KiCad's plot shows larger or
    not at all. Where two pins would meet at one place of the sheet's grid, the part is a box, and `zap library add` says so.
  - A 3D model stands where KiCad puts it: the boxes of 92 models in the STEP files of both agree within 0.02 mm, among them
    every one that KiCad turns.
- *One search.* The query `parts` finds what can be placed by name, value, number, package, pins, stock and price:
  the components of the project, its packages and std, and what the libraries on this machine have beyond them, with the offers of
  the newest supply data. With `fits` it names the real parts that an instance can be, with `like` those for one that is only
  written down (`Capacitor(value: 80nF .. 120nF, v_rated: >= 25V)`), and where there is none, what to ask for instead. It
  fetches nothing and names the libraries that are not here. The editor and agents ask the same.
  - *The parts view.* The library panel searches with the query `parts`, by source, package, price and stock, and shows
    the page of the chosen part, which the query `part` makes: pins with their pads, pads without a pin, parameters, land
    pattern, body, offers and the statement that places it, with `drawings` also symbol, land pattern and body as SVG. The part
    is compiled alone for that, one of a library in a project made of what the library gives, so the page shows what the design
    would get and nothing is written to look. "Use" takes the part into the hand. One that the project does not have is taken
    into it first (`design.add_part`), as `zap library add` does. A participant that only proposes gets a proposal, which names
    the dependency with it and every file. Accepting it fetches the part again and writes it.
- *Files a person downloaded.* `zap library add --from` takes a folder, a `.zip` as a website hands it out, or one file;
  a download of one part needs no name. No crawling and no unofficial endpoints: SnapMagic's terms forbid automated access
  without written permission (verified); the others are treated the same until checked. An official API is used only with a
  written agreement.
  - Whose files they are is read from them (`snapmagic`, `ultralibrarian`, `easyeda`), else `--source` says it, else it is `local`.
  - KiCad's format as websites write it: words without quotes, a symbol that names no land pattern (the only one is taken; of
    several each is named), variants with more or less solder (`-L`, `-M`), and a STEP file beside them. Nothing says how that
    model stands. Six of six from SnapMagic have y up, so those are tilted, and `add` tells that `zap model --on` checks it.
  - EasyEDA's own format ("EasyEDA Source", JSON) is read from its published description: a symbol, a footprint, or both.
    `provenance` has the hash of the file that came. Of 42 footprints of two open boards 42 have the pads and openings
    that KiCad's import gives them.
  - Altium's libraries (`.SchLib`, `.PcbLib`): symbols with their units and drawing, footprints with copper of any shape,
    courtyard, assembly drawing and thermal vias, and the STEP models in them. `add` names what is left out. Of 1989 parts in
    33 open folders of libraries all convert; most have a land pattern that fits, 56 one that does not (mostly mounting pads
    that no pin names), the others name one that their library does not have.
  - Tried with five downloads from SnapMagic, two of them drawn by Ultra Librarian, that lie in open repositories. A download
    from Ultra Librarian's own website was not at hand. EasyEDA's Pro format (`.epro`, `.elibz`) is not read.
  - Files of EasyEDA's official library state that they are for circuits designed in EasyEDA. Zap keeps that text beside the
    modules, and `zap library sources` says to ask before use.
- *Supply sources.* `zap supply fetch --source` takes `jlcpcb-api`, `mouser`, `digikey`, `element14` and `nexar` with the user's own key,
  which comes from the environment and not yet from the OS keychain. Limits are kept, read from the answers where
  a service states them, and a refused key ends the questions. JLCPCB's official API answers by `C` number only, so it refreshes
    parts that a snapshot already has. The terms of DigiKey and Mouser restrict passing their data on, so Git leaves a snapshot with
    offers of theirs, or from Nexar, out: `zap supply fetch` names it in `supply/.gitignore`, and whoever clones the project
    fetches its own. A project with the consent of the source says `[supply] commit = ["mouser"]` in `zap.toml`. The lock keeps
    the chosen offer either way. A release is made from a commit, so it needs a snapshot that is in one. *Open:* none was tried
    with a key, which needs accounts of the user, and what the sources consent to. Nexar counts matched
    parts and stays optional.
- *Datasheet to part.* The user's own agent reads the PDF and writes a `component` draft; Zap runs no model. The PDF is
  kept by its SHA-256 beside the package cache, never in the project. The MCP tool `datasheet` gives the text and the pictures of
  its pages and the form of a draft: every fact names its page and words of the line it was read from (`ds page 3: Supply Voltage`).
  - *Checks.* `zap datasheet check`, and the same over MCP, compares each value with its line: number, unit, column (min, typical,
    max), section (absolute maximum or operating), variant, pin. The pin map is held against the pin table, the pads of the
    package and KiCad's symbol where it is here. What it does not find is not thereby right, and it says so. A distributor's
    parameters as a second source are not compared.
  - *A person.* `zap datasheet view` shows every fact beside its page with the place marked. `zap datasheet confirm` asks about
    each at a terminal and writes who said yes and when to `datasheets/<module>/<Component>.toml`. An entry holds for the exact
    statement and PDF: a changed value, page or edition is open again. An agent's edit of the record is a proposal.
  - *Until then* the part is `datasheet.unconfirmed` (an error in a release), its limits count as unknown and `zap ready` refuses
    it. The rules do compute with its values: a finding they give is worth reading, their silence proves nothing.
  - *Measured* with seeded errors on 15 parts, not with a real agent. On three parts drafted after the
    checks, 149 of 159 errors were contradicted, 8 were told to look at and 2 passed the checks, all of them in facts that stay
    unconfirmed. What passes is the value of another condition read with its own words. A limit that is left out is told
    only where the pin can be recognised, and confirming fact by fact cannot catch it.

== Output formats <proout>

What is built: Gerber X2, Excellon, BOM, CPL, netlists, KiCad export, PDF/SVG views, STEP.

- *Gerber X3 and pick-and-place variants.* Component attributes in the Gerber files; placement files
  per assembler (JLCPCB, PCBWay, generic with IPC-7351 rotations), per variant.
  *Built:* a component layer for each side with parts (`-pnp_top.gbr`, `-pnp_bottom.gbr`), named in the job file and
  left out of the zip for the bare board. `zap export --assembly pcbway` writes the parts list and the centroid file in the
  columns of PCBWay, `jlcpcb` those of JLCPCB, and a stage gets the form of the company it names; everybody else gets
  `-pos.csv` with rotations of IPC-7351, on the bottom turned over about the x axis as X3 and KiCad count them. A variant is a
  context, so each has files of its own. `tools/fab_check.py` reads the layers with gerbonara: every pin on its pad, and the
  rotation explains the pins.
- *IPC-2581 revision C.* One XML with stackup, copper, drills, BOM, netlist and variants; validated
  against the schema and re-read by a viewer in CI.
  *Built:* `zap export --ipc2581 [FILE] --variant CONTEXT` (`zap_io::gerber::ipc2581`). The board is that of the context;
  each variant on the same board has a parts list of its own that says what is fitted, and one on another board is refused
  (`fab.other_board`). The schema wants each designator once in the file, so the lists after the first put the variant
  before it (`UsbOnly:R1`). Tolerances are zero because the design states none, dielectric constants are left out for the
  same reason. The tests validate against the schema and read the file with a parser that is not ours (the crate `ipc2581`);
  `tools/ipc2581_check.py` compares pads, holes, parts, pins and nets with the Gerber files. No graphical viewer runs in CI.
- *ODB++.* Directory format from the same internal manufacturing model as IPC-2581; checked with a
  viewer. ODB++ is controlled by one vendor, so its licence was checked first.
  *Not built (December 2026):* nothing public allows a writer without an agreement with Siemens. Anybody may download the
  specification, but #link("https://odbplusplus.com/wp-content/uploads/sites/2/2024/08/odb_spec_user.pdf")[version 8.1 update 4]
  forbids any use Siemens has not authorized and falls back on its customer agreement; version 7 says that the download
  "does not grant a license to develop software interfaces". The licence comes with the
  #link("https://odbplusplus.com/design/partners/become-a-partner/")[partner programme], whose published terms do not say
  what it costs, or whether it covers open source. A person has to apply and read it. Until then IPC-2581 carries
  the same data.
- *Fab and assembly drawings.* Typst documents from `zap-doc`: outline with dimensions, drill
  table, stackup table, notes, variant marks; assembly drawings per side.
  *Built:* the templates `fab` (outline with dimensions, board data and notes; drill map with its table; stackup as section and
  table; every layer) and `assembly` (picture, one framed sheet per populated side, parts to fit, parts not fitted,
  placement). `board-sheet` draws to a usual scale and says so in the title block. The drill table is data now
  (`board.drills` in `zap.json`), so it has the language of the document; `designators.json` says of every part whether the
  context fits it. Not built: a sheet for the panel.
- *Schematic PDF* with title block and cross-references: @proschem.
- *IDX and IDF:* @promech.
- *Test-point reports.* Test points from parts and `test` modules, coverage per net (which nets can be
  probed, from which side), fixture export (XY, side, pad size), and the bring-up list.
