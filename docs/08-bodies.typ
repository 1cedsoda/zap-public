#import "lib.typ": *

= Bodies, behavior and 3D <bodies>

A module is more than circuit and copper. This chapter covers everything else it can produce (3D body,
behavior, visual state, interaction) and how far the 3D side goes now and later.

Bodies are `body(..)` facts over 3D geometry values (@geomvalue), in a `package`, a `component` or the mech file of a module;
behavior is stated by facts of the facet `model` (@testing). STEP export is built (`zap export --step`, @promech); STEP
import goes through the `CadKernel` port: `body(step("models/usb_c.step"), at:, rot:, tilt:)`.

== One component, every realization <realize>

A module can produce all of these, from one set of parameters:

#table(
  columns: (auto, 1fr),
  [Realization], [What it is],
  [Symbol], [Schematic graphics and pins.],
  [Circuit], [Instances and connections inside.],
  [Footprint and layout], [Pads, copper, courtyard, placement of the inside.],
  [Body], [3D solid: generated from sketches and parameters, or an imported model.],
  [Model], [Behavior for simulation (@testing).],
  [Visual state], [How values show on the body: an LED's emission from its current, a display's image, a
    button's travel, a relay's contact, a fan's rotation, temperature as color. Not planned yet.],
  [Interaction], [Not planned yet. Inputs a person can give in the viewer: press a button, turn a knob, plug a connector, flip
    a switch. They become stimulus for the simulation.],
)

Two consequences:

- *A package is generated together with its footprint.* `Qfn(pins: 32, pitch: 0.5mm, body: 5mm)` yields pads,
  courtyard, symbol outline and the 3D body from the same numbers, so they cannot disagree. Height and
  standoff are fields that the mechanical checks read.
- *A finished assembly is a module.* A system-on-module is a board with parts; exported as a component it
  has the ports of its connector or castellations, a footprint, and as its body the complete populated board
  in 3D. Placed on a carrier it behaves like any other part: checked for height and collision, its inner nets
  reachable by path for cross-board checks, its own tests still valid. The same holds for a tactile button
  (schematic symbol, footprint, body with a moving cap, interaction "press") and for a cabinet module.

```zap
/// A tactile button: its land pattern and its body come from the same numbers.
package Tact(dx: Length = 6.5mm, dy: Length = 4.5mm) -> [layout, body] {
  let shape = rect(1.0mm, 0.7mm)
  pad("1", shape: shape, at: (-dx / 2, dy / 2))
  pad("2", shape: shape, at: (dx / 2, dy / 2))
  pad("3", shape: shape, at: (-dx / 2, -dy / 2))
  pad("4", shape: shape, at: (dx / 2, -dy / 2))
  let base = body(extrude(rect(6mm, 6mm), height: 3.5mm), material: Plastic)
  let cap = body(cylinder(d: 3.5mm, height: 1.5mm), material: Plastic, at: (0mm, 0mm, 3.5mm))
}

component TactSwitch(
  package: Package = Custom(Tact()),
  pads: {Pin: PadId} = { a: [1, 2], b: [3, 4] },
) {
  port a: Net
  port b: Net
}
```

*Live simulation in the viewer* is a possibility, not planned work: with visual state and interaction, the 3D view would
become a running prototype. Press the button, the transient simulation continues with the new stimulus, and the LED body
lights according to its current.

#risk[Firmware decides most visible behavior][A blinking LED is usually firmware. Three levels, in order of
cost: (1) behavioral models written by the designer, which is what the concept supports from the start; (2)
a pin-level script of what the firmware does, as a test bench; (3) running the real firmware in an emulator
coupled to the circuit simulation. Level 3 is a large extension that depends on third-party emulators and is
not planned in detail (unverified which ones fit). Interactive speed is a second limit: SPICE-level simulation
of a whole board is not real time, so the live view uses simplified models and says so.]

== 3D modeling: the staged path <solid>

In the long run the 3D side may grow towards a parametric modeler in the manner of Fusion 360 or a generative
one in the manner of Grasshopper. Modules already are both ideas: a parametric feature history is a module whose
body is a list of operations on sketches, and a generative node graph is the dataflow between parameters and
modules. Neither is built now. What is built, and what is merely kept possible:

#table(
  columns: (auto, 1fr, 1fr),
  [Stage], [Capability], [Status],
  [1], [*2D sketches with constraints* on planes: board outlines, cutouts, footprints, panel layouts, floor
    grids. *3D visualization*: extruded layers, generated part bodies, imported STEP models, cables as curves;
    measuring, sectioning, collision by bounding bodies and meshes.], [Built with the board and device scales.],
  [1b], [*Generated solids without a kernel*: extrude, revolve, sweep along a path, boolean of prisms, patterns,
    as meshes with exact analytic profiles. Enough for part bodies (chip packages from footprint parameters,
    connectors, buttons, heatsinks, standoffs), simple brackets and covers, and mechanical checks by height and
    profile.], [Built with the board scale, because components need bodies (below). Materials and emission driven
    by values are not.],
  [2], [Simple generated solids from sketches (extrude, revolve, holes, pattern) for part bodies, standoffs,
    brackets, simple enclosures; exact collision and clearance.], [Later; exact B-rep *modelling* needs a
        kernel. STEP *export* of extrusions, drilled boards and placed part bodies does not and is built
        (`zap_io::step`, AP214 and AP242).],
  [3], [Full parametric solid modeling: feature history, fillets, shells, lofts, assemblies with joints,
    drawings.], [Possible; a large product of its own.],
  [4], [Generative modeling: a node-graph view onto the same source, where parameters, components and code
    components are nodes.], [Possible; mostly a view, since the dataflow already exists in the language.],
)


What is done now so that stages 2 to 4 need no rebuild:

- Sketches are general from the start: any plane in space, the full constraint vocabulary, not a PCB-only
  outline editor.
- The IR has a *body* type with exchangeable representations: mesh (for display), reference to a STEP file
  (opaque), and later a B-rep. Stage 1 code only ever asks a body for its mesh, bounds and transform.
- Modeling operations are ordinary functions (`extrude(region, height:)`), so a feature history is
  just source in file order and gets Git, diff, parameters and agents for free.
- The solid kernel sits behind the `CadKernel` port (@promech): OpenCascade in a separate process,
  first for STEP import; no kernel is linked into the core, and there is no `zap-solid` crate. A pure-Rust
  kernel stays a candidate for later (unverified).
