#import "lib.typ": *

= Parametric layout <layout>

== Basic idea

In mechanical CAD a sketch describes geometry through dimensions and relations; change a dimension and the rest
follows. The same applies here to placement, footprints, board outline and partly to tracks. Layout is the second
output of a module: every module has its own coordinate system, children sit relative to it. It is written in
`x.pcb.zap`, next to the circuit in `x.zap`; its statements are calls of std functions, and shapes are ordinary values
(@geomvalue).

== Three ways to place

#table(
  columns: (auto, 1fr, 1fr),
  [Kind], [In the source], [For what],
[Free], [`place(c_out, at: (12.5mm, 3mm), rot: 90deg)`], [Manual work; the normal case for most things],
  [Constraint], [`near(c_in, u1.vin, max: 2mm)`, `align(rs, shape: row, pitch: 2.54mm)`],
    [Intent that should survive changes],
  [Code], [`place(led, at: axis(n: 8, pitch: 5mm))`, or a `gen` block], [Patterns, grids, circles, derivations from
    parameters],
)

All three end up in the same system of equations. Freely placed objects are fixed values in it until a constraint
moves them. `place` states only a pose; everything else about position is a relation (@relations). As in CAD, the UI shows what is under-determined (freely movable), determined or contradictory.

== Constraints

```zap
// buck.pcb.zap, the layout of the module `Buck`
place(u1, at: (0mm, 0mm))
near(c_in, u1.vin, max: 2mm)                      // decoupling close to the pin
align([l1, u1], axis: x)
same_side(u1, c_in)
symmetric(c_out[0], c_out[1], about: segment((0mm, 0mm), (0mm, 10mm)))
loop(c_in, u1.vin, prefer: lower)                 // a small input loop
keepout(l1.courtyard, on: [inner(1)])             // no ground under the inductor
```

Vocabulary: distance, angle, alignment, symmetry, equality, "inside", "on the same side", ordering, arrangements
(row, column, circle, grid), closeness and distance of parts, the area of a loop. Hard bounds (`eq`, `min`, `max`) have to
hold, `prefer` is a wish. Every relation is also a check. Electrical quantities may feed into geometry: without a stated
width, a routed track gets the one its net's current needs.


== Sketch geometry: entities, anchors, construction <sketch>

Constraints need something to hold on to. The geometry layer is a 2D sketcher of the kind mechanical CAD has,
and everything geometric in a design (footprint, symbol, board outline, placement, zone, cutout, panel, later
3D profiles, @solid) is drawn with it.

*Entities.* Points; curves (segment, arc, polyline, spline); regions (rectangle, also rounded, circle, polygon, slot, and
what a closed curve bounds). Regions are added, cut and offset (`a + b`, `a - b`, `a & b`, `offset`, `fillet`), and every
shape can be moved, turned and mirrored. They are values with exact coordinates in nanometres.

*Anchors.* Every entity has named points and directions that relations, dimensions and snapping refer to, addressable from
the source, the UI and the API alike.

#table(
  columns: (auto, 1fr),
  [On], [Anchors],
[Curve], [`start`, `end`, `at(c, t)` for a fraction 0..1, `normal`; an arc also `center`],
  [Region], [`left`, `right`, `top`, `bottom` (the edges of its box), `centroid`; a circle also `center`],
  [Pin], [The centre of its pad.],
  [Instance], [`origin`, `center`, `courtyard`; `rel(anchor, (dx, dy))` is a point in the frame of the part and moves with
    it.],
  [Track], [Its ends, and its nodes, vias and junctions by id (@trackstorage).],
)

A module gives its layout a stable outside with `out`s (`out mating_face: Curve`). Users of the module relate to those
names, not to internals, so the inside can change without breaking the layout around it.

*Construction geometry.* Any shape can be marked with `construction(..)`: it takes part in solving, carries anchors,
is visible in the editor, and is never manufactured. Centerlines, symmetry axes, pitch circles and
guide rectangles are construction geometry.

A *sketch* is a block of entities and relations. The solver moves the entities as little as possible from where they are
written until all relations hold:

```zap
let bracket = sketch {
  let base = segment((0mm, 0mm), (10mm, 0mm))
  let side = segment((10mm, 0mm), (10mm, 5mm))
  let mid = construction(segment((5mm, 0mm), (5mm, 8mm)))      // an axis
  let tab = segment((3mm, 5mm), (7mm, 5mm))
  fixed(base.start)
  horizontal(base)
  coincident(base.end, side.start)
  perpendicular(base, side)
  dist(base.start, base.end, eq: 20mm ± 0.2mm)
  symmetric(tab.start, tab.end, about: mid)
}
let holes = polar(center: (0mm, 0mm), d: 40mm, n: 6)            // a bolt circle: points with the keys 0..6
```

*Constraints.* The set of a sketcher:

*Constraints.* The full set of a sketcher:

#table(
  columns: (auto, 1fr),
  [Group], [Constraints],
[Position], [`coincident`, `on` (point on curve), `fixed`, `midpoint`, `concentric`],
  [Direction], [`horizontal`, `vertical`, `parallel`, `perpendicular`, `collinear`, `tangent`, `angle`, `dir`],
  [Size], [`dist`, `dist_x`, `dist_y`, `equal`, `ratio`],
  [Arrangement], [`symmetric`, `align`, `distribute`, `order`],
  [Inequalities], [`min:` and `max:` on any size; `inside`, `outside`, `clearance`, `same_side`],
  [Patterns], [`axis`, `along`, `polar`, `grid`, `product`, `clip` make collections of points (@nextpatterns).],
)

Dimensions are constraints with a value, and the value can be a parameter, a range, or an expression over parameters and
fields. `distance(a, b)`, `length(c)` and `area(r)` only measure and are available as values to checks.

*In the editor.* Snapping offers anchors and creates the matching constraint when the user accepts it (drop a
point on a midpoint: `midpoint`; drag an edge until it is parallel: `parallel`), which is written as one source
line. Relations are shown as glyphs on the geometry, degrees of freedom by color, and dragging moves only
what is still free. An agent uses the same anchors by name through the API.

#risk[Stable names for geometry][If constraints refer to "edge 2" and a parametric change adds or removes an edge,
indices shift and constraints attach to the wrong place; mechanical CAD knows this as the topological naming problem.
Countermeasures: there are no indices, only anchors by role (`left`, `start`) and names an author gave; the items of a track
have ids; a reference that no longer resolves is an error, never a silent re-attachment.]

== The solver

Two separate problems, two solvers:

+ *Values and selection* (intervals, discrete parts, pin assignment): constraint propagation over intervals plus
  search. Belongs to `zap_geom::solve`.
+ *Geometry* (real unknowns, nonlinear equations and inequalities): a numeric solver with decomposition into
  independent subsystems, degree-of-freedom analysis and diagnosis of over- and under-determination. Belongs to
  `zap-geom`.

#decision[Geometry solver][Start with an own, pure Rust solver (Newton/Levenberg-Marquardt with analytic
derivatives, decomposition by connectivity), because inequalities (`<=`) are mandatory. planegcs from
FreeCAD serves as a reference for comparison. Several young Rust solvers with a WebAssembly target exist;
one of them may shorten the start if license fits. Determinism across platforms is required of verification
and derived queries, not of a fresh solve: the solver's float result is snapped to exact nanometres at its
boundary and pinned (@pinlock).]

Rules for its behavior:

- *Least change.* The solver starts from its pinned result (@pinned) and moves as little as possible. A change
  in one corner must not upend the whole board.
- *Hierarchical.* Each component first solves its inside and appears to the outside as a rigid body with
  parameters. That keeps the systems small and makes layout blocks reusable.
- *Explainable.* On contradiction it names the constraints involved, with source location.

*Placement as built.* Relations and open poses (`place(x, rot: 90deg)` without `at`) are solved together with the
geometry solver. Each part is a rigid box (its courtyard, axis-aligned on the board;
size and rotation stay, a rotation is stated, never solved), anchors are fixed offsets in it (pad centers,
origin, center). Parts whose pose is open move unless `locked`; all others are fixed. Moved parts keep their
courtyards apart from the other parts on their side and stay inside an explicit convex outline; these
implicit rows are added in a second pass that starts from the solution without them, so each pair is kept apart along the axis where it overlaps least near its goal. Least change: a movable part starts from its pinned
position (`zap.lock/place/`), else from a seed next to what it is near. A conflict names every statement involved as a
label. Not yet: hierarchical solving (blocks move only as a whole), rotation as an unknown.

#decision[Soft objectives enter as weighted residuals][Purposes and the wishes of relations (`prefer`) want parts close
without requiring it. The solver adds them as weighted least-squares rows next to the weak pull toward the start, below
every constraint, so a soft term can never produce a conflict.]


== Parametric footprints

```zap
/// A two-terminal chip: pads by IPC-7351 from its dimensions, seen from its side of the board.
package Post2(length: Length, width: Length, terminal: Length, density: Density = Nominal) -> [layout, body] {
  let l = computed_land(length, terminal, width, goals_of(Chip, density))     // a function: Z, G, X
  let shape = rect((l.z - l.g) / 2, l.x)
  pad("1", shape: shape, at: (-(l.z + l.g) / 4, 0mm))
  pad("2", shape: shape, at: ((l.z + l.g) / 4, 0mm))
  marking(on: courtyard(near), shape: rect(l.z + 0.5mm, l.x + 0.5mm))
  line(on: silk(near), shape: segment((-0.2mm, l.x / 2), (0.2mm, l.x / 2)), width: 0.12mm)
  body(cuboid((-length.nominal / 2, -width.nominal / 2, 0mm), (length.nominal / 2, width.nominal / 2, 0.35mm)), material: Ceramic)
}
```

Consequences:

- A company sets its soldering preferences (density level, mask expansion, paste reduction) once as parameters;
  all footprints follow.
- Fab profiles can influence footprints (minimum mask sliver) without anyone touching pads.
- Imported footprints (`package: Fixed("name")`, a KiCad file of the project) have fixed pads. A tool suggests the
  matching parametric family ("this is `SOIC(8, 1.27mm)` with a deviation under 20 µm").


== Layers are bound, not global <layers>

Layer names are the last global namespace classic tools have: a footprint says "F.Cu" and hopes the board
agrees. Here a component never names a physical layer. Its geometry refers to *layer roles*, and whoever
instantiates it binds those roles to the layers that actually exist. Layers behave like ports for geometry.

*Roles.* A role is a typed name for what a layer is for. A footprint written against `near` works on either side: mounting
it on the bottom rebinds `near` and `far` and mirrors the geometry, with no second footprint and no layer swapping pass.

*The stackup defines what exists.* A board's stackup is a value: its physical layers from the top, each with its material
and thickness.

```zap
let main_stack = Stackup {
  layers: [
    copper(), prepreg(name: "2116", thickness: 0.12mm), copper(weight: 17.5µm),
    core(name: "FR4", thickness: 1.2mm),
    copper(weight: 17.5µm), prepreg(name: "2116", thickness: 0.12mm), copper(),
  ],
  finish: Enig,
}
```

*Binding.* On placement the roles of a part are bound to layers of the surrounding stackup:

#table(
  columns: (auto, 1fr),
  [Case], [What happens],
  [Standard roles], [Bound automatically from the placement: side decides `near` and `far`, the stackup
    supplies mask, paste, silk for that side. Nothing to write.],
  [A module that needs a stackup], [Declares `ambient stackup: Stackup` and reads its layers; the board binds it with
    `with stackup: main_stack` (@ambient).],
  [A layer as a choice], [A parameter of type `Layer` (`feed: Layer = top`), which the instantiating module decides.],
  [A role the stackup does not have], [The error `layer.region` at the statement: copper on `inner(3)` of a four-layer
    board does not disappear silently.],
)

Because a binding is explicit, it takes part in everything else: a layout block reused on a 4-layer and a
6-layer board resolves its layers against the board it is on; a rigid-flex region is a different stackup for part
of the board, and components placed there bind to it; rules can speak about roles (`no Silk over Mask
openings`) without knowing layer names.

*Out to other formats.* Each standard role carries its mapping to foreign names: KiCad layer names, Altium
layer types, Gerber file functions (X2 attributes). Custom roles need a mapping to export, and an importer
turns foreign layers into roles, asking only where the source used a layer in a non-standard way.

#decision[No global layer names][Geometry is written against roles; stackups define physical layers; binding
connects the two and is checked like a type. Standard roles bind automatically, so the common case needs no
extra text, and a layer that does not exist is an error instead of geometry that silently disappears.]

=== Layer names and stackup ownership <layernames>

There are three name spaces, each with one owner:

#table(
  columns: (auto, 1fr, 1fr),
  [Name space], [Names], [Used where],
  [Board roles], [`top`, `bottom` (the outer copper sides), `inner(n)` counted from `top`; per side the
    semantic layers `mask`, `paste`, `silk`, `courtyard`, `fab`, `assembly`, `glue` (`silk(top)`); whole-board
    layers `outline`, `drill`, `vscore`, `notes`; layers a library declares (`carbon`, `stiffener`).], [Every
    fact in a board or module: `place(c, side: bottom)`, `zone(gnd, on: inner(1))`, `via(.., span: (top,
    inner(1)))`, `route(usb, on: [top, bottom])`. Declared in `std::layers`.],
  [Part roles], [`near`, `far` (the side the part is mounted on and the opposite), `near_inner(i)` counted
    from `near`, and the semantic layers as `mask(near)`.], [Only inside `package` and `symbol` modules, so a
    footprint works on either side.],
  [Physical layers], [`L1 .. Ln` and the dielectrics, named by the stackup value.], [Only in stackup values,
    in a region's layer map and in export mappings; design facts never name them.],
)

- *Binding.* `top` and `bottom` are the outer copper layers of the stackup in force, `inner(n)` its n-th
  inner copper layer from the top. Placing a part on `bottom` binds `near` to `bottom`, `far` to `top` and
  mirrors the geometry. A `pad(..)` without `layers:` is an SMD pad on `near` with mask and paste from the
  padstack defaults; `pad(.., layers: through)` is a through pad. Export names (KiCad `F.Cu`, Gerber X2
  `Copper,L1,Top`) are a table on the role and the physical index in `std::layers`.
- *The board owns its stackup.* Stackups are values (`Stackup { layers: [copper(), prepreg(name: "2116", thickness: 0.12mm), ..] }`,
  std constructors such as `Hdi6(..)` or `Jlc04161H_7628`). A `board` module declares the stackups it supports, as a header parameter whose type it
  defines (`enum MainStack { RigidFlex, Rigid }`, mapped to stackup values in its body). A context selects one of
  them through the root (`root: Main(stack: Rigid)`) but never defines a stackup. The board binds the selected
  stackup as an ambient parameter for its children (`with stackup: main_stack`, @ambient); SI rules, impedance profiles and via spans
  read that binding (or the region's), never "the context's stackup".
- *Targets do not own stackups.* A `std::fab` profile lists the stackups the fab offers and its capability
  bounds; the rule `fab.stackup` checks that every region's stackup is one of them or within the bounds.
- *Regions.* A board is one or more stackup regions (`stackup_region(stack, area:, layers:)`, rigid or flex).
  A region maps its layers onto the board's physical layers (`layers: {"L1": "L3", "L2": "L4"}` for a two-layer flex
  tail that continues L3 and L4 of a rigid part, which lie on a flexible core there: FR4 does not leave the rigid part); copper continues across a region boundary only on mapped
  layers, and a board role resolves per region (copper on a role the region does not have is the error
  `layer.region`). Bends form a tree from a root region; each region has a frame composed of the bend
  transforms along that tree, and parts placed in a region use that frame in 3D. `fold_state(name, angles:)` names a
  position beside `flat` and `bent`; `zap view --3d --fold <name>` shows it, fab outputs are always flat, collision
  checks run in every fold state the board names (@promech).
- *Areas, three words.* `zone` is a copper pour only; `stackup_region` is a stackup area; `room(module,
  area?)` is a placement and rule scope (@prolayout); height keep-ins are `keepin(area, height:)` facts.

== Tracks are constrained geometry <trackconstraint>

Interactive push-and-shove moves tracks as a side effect of where the cursor went, and the result depends on
the history of the session. That is not acceptable as the stored form: the same source must always give the
same copper. What is stored is each track's own nodes as constants plus the relations that tie it to other
things. The interactive router (@proroute) proposes new nodes for the dragged track *and* for shoved
neighbours; accepting the drag writes them all in one transaction (@trackstorage). The geometry solver
re-solves only relations (`follow`, `parallel`, attached ends) when something they refer to moves, with
least change from its pinned result (@pinned). The router shows the solver's answer while dragging.

A track is a chain of straight segments between named items, so the relations between points and lines apply to tracks,
pads, vias and parts alike.

*Attachment.* An end is attached to a pad, a via, a point on another track (a junction), or a component
anchor. Attached ends follow what they are attached to; the track between them is re-solved.

```zap
let clk = track([u1.clk_out, u2.clk_in], on: top)
let dp = track([j1.dp, u1.dp], path: [node(id: "a", at: (5mm, 0.2mm)), auto(), node(id: "b", at: (25mm, 0.2mm))])
let dn = track([j1.dn, u1.dn], path: [node(id: "a", at: (5mm, -0.2mm)), auto(), node(id: "b", at: (25mm, -0.2mm))])

bundle([dp, dn], spacing: 0.2mm)                    // run side by side
skew(dp, dn, max: 0.1mm)
parallel(dp, dn, between: (dp.a, dp.b))             // for a stretch, between two items
straight(clk, within: osc_area)                     // no corners inside the region
follow(shield, clk, offset: 0.3mm)                  // tracks the other one at a fixed distance
same_length([dp, dn], tol: 0.5mm)
```

Stretches are named by their items, never by a segment number, because numbers shift when the router adds a corner.

#table(
  columns: (auto, 1fr),
  [Group], [Track constraints],
  [Attachment], [end on pad, via, junction, anchor],
  [To each other], [`bundle` (spacing, order), `parallel`, `follow`, `symmetric`, `same_length`, `skew`, `no_cross`],
  [To components and geometry], [`dist`, `clearance`, `inside` or `outside` a region, `on` a curve],
  [Shape], [`straight` over a stretch or region, `horizontal`, `vertical`, `dir`, `angle`, `bend_radius`, `max_vias`],
  [Electrical], [`profile` (the width an impedance needs), `path_length`, `tune`; width and length from the net's fields (@spec)],
)

- A *bundle* is a group of tracks that behaves as one object: it is routed, moved and constrained together,
  and its members keep their relative spacing and order. Differential pairs and buses are bundles.
- Constraints may hold for a stretch of a track instead of the whole (`between`, `within`), because
  a bus is parallel in the open and fans out at both ends.
- Relative orientation works across the hierarchy: a track constrained to a component's axis rotates with
  the component.
- When a part moves, attached ends follow, constrained stretches are re-solved, and unconstrained vertices
  stay where they are; where no valid solution exists, the track is marked for rework with the constraint
  that failed. This is deterministic and is the precise meaning of routing stage 1 below.

== Tracks

Tracks are the hardest part because they are dense, numerous and shaped by hand.

#table(
  columns: (auto, 1fr),
  [Stage], [Representation],
  [1 (start)], [A track as a sequence of points relative to the owning component, ends bound to pads (path instead
    of coordinate). If a part moves, the bound ends follow, and the rest is flagged "needs rework".],
  [2], [Interactive router with push-and-shove and walkaround, DRC while dragging, differential pairs, length
    tuning.],
  [3], [*Topological routing*: what is stored is on which side a track passes which obstacle; the exact geometry
    is computed from that. Routing then survives a parametric change.],
  [4], [Constraint-driven autorouting for non-critical nets; rules from interfaces steer the critical ones.],
)

#risk[Parametrics and routing][Stage 3 is close to research. The concept must not depend on it: stages 1 and 2
already make a full tool in which parametrics apply to placement, footprints and outlines, and tracks are
reworked as usual.]

Status: stage 1 is @trackstorage, stage 2 is the interactive router (@proroute), stage 4 is
the routing solver for `auto` spans (@runclass); stage 3 is not planned.


== Track nodes <nodes>

A track is not only a line between two pads. It is a chain of *nodes* joined by *spans*, and both are objects
with paths. Nodes are what the designer controls; spans are what gets routed between them.

```zap
let supply = track([j1.vbus, u1.vin], width: 0.8mm, path: [
  node(id: "n1", at: (8mm, 4mm)),                     // hand-routed: the span to here is a straight line
  node(id: "fuse", at: (12mm, 4mm)),                  // pinned by hand
  auto(),                                             // left to the router
  node(id: "split"),                                  // no place of its own: relations decide
  auto(layer: inner(1), width: 0.5mm),
])
on(supply.split, edge.left)                           // constrained, solved
```

#table(
  columns: (auto, 1fr),
  [A node can], [Meaning],
  [Have a position mode], [`fixed` (a constant), constrained (any sketch constraint, @sketch), or `free` (the
    router or solver decides). Pads, vias and junctions are nodes too.],
  [Be a junction], [Three or more spans meet; the branching topology of a net is explicit (star point, daisy
    chain, T with stub limit).],
  [Change the spec], [Statements on a node apply from there on along the track: width, layer (the node
    becomes a via), impedance target, clearance class, neck-down into a fine-pitch area and back out.],
  [Carry electrical meaning], [A test point, a Kelvin sense tap, a current measurement point, the place where
    length is measured from or to (`path_length(t.a, t.b, eq: 20mm ± 0.2mm)`).],
  [Anchor constraints], [Everything in @trackconstraint can refer to a node or to the span between two
    nodes, which is how "parallel between here and there" is written.],
)

Each span has a routing mode of its own:

#table(
  columns: (auto, 1fr, 1fr),
  [Mode], [Stored], [When parts move],
  [`manual`], [The vertices, as constants.], [Kept; ends follow their nodes; flagged if invalid.],
  [`guided`], [A few waypoint nodes and constraints.], [Re-solved through the waypoints.],
  [`auto`], [Nothing but the mode and its rules; the result is a pinned routing result (@pinned).],
      [Rerouted when asked (explicit run class, @runclass); stale until then.],
)

- Mixing is the point: the critical stretch of a net is `manual` or `guided`, the rest `auto`, on the same
  track. Nets without a track are routed as a whole, by the most specific `route(nets, ..)` that names them.
- Any span can be converted: accepting an autorouted result as `manual` writes its vertices into the source;
  releasing a manual span to `auto` deletes them. Inserting a node into a span splits it without moving
  copper.
- A track without explicit nodes is the simple case: two pad nodes and one span. The hand user never sees
  the word "node" until they pin a point or change width mid-track.
- Topology is declared independently of geometry, so the order in which a net visits its pins (and where it
  branches) is checked even for autorouted spans.

=== Storing tracks <trackstorage>

A track is one call: its two ends and a `path` of items. Every item has an *id* that is a path segment of
the track (`vbus.fuse`), either a name the designer gave or a short id the tool wrote when it created the
item (`n7`); ids are never reused within a track and never derived from position.

```zap
// main.pcb.zap
let vbus_track = track([j1.vbus, u1.vin], width: 0.5mm, path: [
  node(id: "n1", at: (8mm, 4mm)),                       // hand-routed: constants
  node(id: "fuse", at: (12mm, 4mm)),
  auto(layer: inner(1)),                                  // the span to the next item is routed by the solver
  node(id: "split", width: 0.3mm),                        // position from relations; neck-down from here
  guided([node(id: "w1", at: (30mm, 9mm))]),             // re-solved through the waypoint
  via(id: "v1", at: (34mm, 9mm), span: (inner(1), top)),
  junction(id: "tap"),                                    // another track may end at vbus.tap
])
on(vbus_track.split, edge.left)                          // `edge` is the area the outline was made from
path_length(vbus_track.fuse, vbus_track.split, eq: 20mm ± 0.2mm)
```

- *Spans.* The span between two consecutive items is manual (straight between constants) unless an `auto(..)`
  or `guided(..)` item stands between them. A track without a path is one `auto` span. An `auto` span is a
  routing solver result, pinned per board (@pinscope); manual spans and nodes are source, never pinned.
- *References by id only.* Relations, stretches and tuning refer to ids; a reference to an id that no longer
  exists is the error `node.missing`, never a re-attachment to whatever is now at that position.
- *Write-back.* The operation `SetTrackPath(track, after: id, before: id, items)` in `zap_session::ops` replaces the
  items strictly between two ids (or an end), so every id, mode and relation outside that stretch survives;
  new items get fresh ids. One drag is one transaction over all tracks it changed.
- *Shoving automatic copper* (decided). When a shove moves an `auto` span, the shove writes that span as hand
  nodes (the `auto(..)` item is replaced) in the same transaction, shown as a proposal before the drag ends,
  so automatic copper never changes silently and the routing solver never moves it again.
- *Live preview* (decided). The drag runs in the editor server behind the protocol query `RouteDrag`; the
  client only draws the preview, and nothing is written before release.
- *When a pad moves.* If a pad that a track ends on moves (a footprint changed by part selection), the end
  follows, the stated nodes stay and `route.rework` lists the track. Under a change class narrower than
  `Geometry` such a footprint change is refused (@change).

  == Copper is constructed: wire and shape <construct>

A track is two things at once, and the model keeps both:

- *As a wire* it is a path with a width on a layer, belonging to a net: what the router pushes, what length
  tuning and impedance rules read.
- *As a shape* it is the copper polygon that path produces, and shapes can be worked on: cut, joined, widened,
  necked, chamfered, given teardrops, relieved around a pad.

The shape is derived from the wire by a list of operations, and every later consumer reads the result:

```zap
let wide = track([u1.sw, l1.a], width: 2mm, path: [node(id: "n", at: (5mm, 0mm))],
  cut: slot(from: (5mm, 1mm), to: (5mm, 0mm), width: 0.3mm))        // steer the current past the sense point
copper(sw, on: top, shape: wide.shape & rect(2mm, 4mm, at: (8mm, 0mm)) + circle(d: 3mm, center: (8mm, 0mm)))
```

After such operations the object still knows its net and its wire, so it stays selectable and routable as a
track. Its electrical figures (narrowest cross-section, resistance, current capacity, clearance to neighbors)
are recomputed from the final shape and checked against the net's fields. A cut that separates the copper
into two pieces is a finding, not a silent open circuit. Zones, planes, thermal reliefs, cutouts in planes
and board outlines are the same mechanism: a base shape plus operations.

#decision[Constructed, not moved][Nothing in a design is a mutable object that tools push around. Every
object is the result of a construction: a placement from constants and constraints, a shape from a base and
operations, a board from components. When something earlier changes (a pad size, a hole position, a part),
everything built on it is rebuilt. Hand design is the case where the construction has only constants: a
dragged part is a changed number in the source, a hand-routed track is a list of points. The UI edits those
constants, or adds an operation, and never stores a result.]

Order matters only where operations do not commute (a cut before or after a union). Elsewhere the compiler
orders by dependency, not by position in the file, so a design is a dependency graph and not one long history;
a change rebuilds only what depends on it. This avoids the classic weakness of history-based CAD, where an
early edit replays everything. What remains of that weakness is naming (@sketch): an operation that refers to
"the third edge" must fail loudly when the edge is gone.

Results are cached in the derived data, not stored in the source, so opening a project does not recompute
every pour, and Git diffs show the construction, not thousands of polygon vertices. Constructed copper is a
derived query, not a solver result, so it is never pinned (@solverrule).

== Layout reuse

Because a block brings its layout along, multi-channel design is no special case:
`let channel: [Channel; 8] = Channel() { .. }` produces circuit and layout eight times. Change the layout of
`Channel` and all of them change. A deviation in one place is an `override` at that path and visible in the
diff. Copies on a regular pitch are a lattice pattern of the module (@nextpatterns); the solvers start each copy
from the places and wires they found for the first. When a channel was laid
out at the parent level, the refactoring "move to module" moves the place and track facts of `channel[0]`
into `Channel` with paths made relative; there is no "linked copy" state.


== Schematic layout

The schematic is a view, not a source. It arises from the circuit plus presentation data in `.sch.zap` (positions, labels,
the way of wires). Where data is missing, automatic arrangement takes over (signal flow left to
right, supply top/bottom). Manual positions are free placements as in the layout and survive changes as long as
the path exists. Several views of the same circuit are possible (overview, power tree, detail sheet).

As built: a symbol is chosen like a footprint, by the part's parameter `symbol: Symbol` (`std::symbol`),
and generated by a library of generators registered per enum variant (`zap_model::schematic::Library`): the two-pin
passives, transistors, op-amps with units, a crystal with its case, connectors, and boxes whose pins a part
may group by side (`Box { left: [[xin, xout], [run]], .. }`; the RP2040 groups its pins by function). Box pins
take their sides from meanings (supply top, return bottom, outputs and regulator outputs right, inputs
left) and sit in groups. The schematic file places symbols at a position or relates them (`near`, `align`), and a part with
a purpose sits by the pin it serves. Moving a symbol in the editor writes `place(x, at: ..)` into the schematic file
(`zap_protocol::op::Operation::SetSymbolPlacement`). The schematic is one canvas per module; pages, frames and
cross-references belong to documents (@proschem).

== Board, stackup, panel

The board is a module too, of the kind `board`: its outline is a region, its stackups are values it owns
(@layernames), its holes relate to the enclosure. A panel is a module of the kind `panel` that places boards and generates
tabs, fiducials and rails (@build). Multi-board systems are modules whose ports are connectors.

The board states its outline as a region: `board_outline(fits(all, margin: 2mm), radius: 1.5mm)` (around the solved
courtyards), `board_outline(rect(60mm, 40mm, radius: 2mm))`, or one imported from mechanical design
(`board_outline(closed(import_shape("mech/enclosure.dxf", layer: "BOARD")))`). Mounting holes are parts
(`std::mech::MountingHole`, package `MountingHole { drill, pad }`: non-plated, or plated with a pad), placed
and constrained like any other part. One scene serves both views: the 2D layers and the 3D bodies (generated
footprint bodies and the outline extruded by the stackup's thickness); `zap view --board [--3d] --png
out.png` renders it headless through the GPU renderer, 3D from an orbit camera.

