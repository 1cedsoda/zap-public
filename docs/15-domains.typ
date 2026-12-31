#import "lib.typ": *

= Scales and domains: from pad to server room <domains>

ZapDesigner is meant for electrics and electronics at every scale: a footprint, a board, a device made of several
boards with cables and an enclosure, a control cabinet, a building installation, a server room. This chapter
defines how one model spans those scales, what the core must provide for it, and where the scope ends. The
statements about third-party tools, formats and standards in this chapter are not researched.

#note[What exists][`std::conductor`, `std::wiring`, `std::cabinet` and the mating part of `std::connector` (section 9.8 of the specification) cover
connectors, cables, wires, terminals, breakers and rails. A net ends at a connector; `system_net` follows it over
conductors. `spec/corpus/device.zap` and `cabinet.zap` are the tiny designs of this chapter. Not there yet: harness
drawings, routes in 3D, ducts, selectivity and roll-ups.]

== One model, five scales

#table(
  columns: (auto, 1fr, 1fr, 1fr),
  [Scale], [A module here is], [Its children are], [Connections are realized as],
  [Part], [Footprint, symbol, padstack, cell], [Pads, shapes], [Copper shapes],
  [Board], [A PCB, a flex circuit], [Parts, sub-circuits], [Tracks, vias, zones],
  [Device], [A product: several boards, enclosure, displays, batteries, fans], [Boards, modules, cables,
    mechanical parts], [Board-to-board connectors, cables, flex circuits, harnesses],
  [Cabinet / rack], [Control cabinet, distribution board, server rack], [Devices, DIN-rail gear, terminals,
    PDUs, patch panels], [Wires in ducts, cables, busbars, patch cords],
  [Installation], [Machine, building, server room, site], [Cabinets, racks, field devices, loads], [Cable runs
    on trays and in conduits, fiber, busways],
)

It is the same mechanism at every scale: a module with parameters and ports instantiates children, connects
their ports, and places them in its own coordinate system. A board is a module whose ports are its connectors.
A device instantiates boards. A rack instantiates devices. A room instantiates racks. Nothing in the language
distinguishes the scales; the domain libraries do.

```zap
// controller.zap: two boards from their own files, and a cable between them
device Controller() {
  let main = MainBoard()
  let sensor = SensorBoard()
  let case = Enclosure()                               // a bought one is a component with a BOM line

  let loom = PlugCable(family: "JST PH", n: 4, section: gauge(Awg24), length: 100mm .. 150mm, i_rated: 2A)
  let at_main = Mate(family: "JST PH", n: 4) { plug: loom.a, socket: main.link }
  let at_sensor = Mate(family: "JST PH", n: 4) { plug: loom.b, socket: sensor.link }

  // The supply crosses the device, and what the cable drops there and back leaves the sensor enough.
  assert (system_net(main.link.pin[0]) & nets of sensor).len == 1
  assert 2 * loom.resistance * 0.1A <= 20mV
}
```

```zap
// controller.mech.zap: the boards stand on the posts of the enclosure
place(main, at: case.post_a)
place(sensor, at: case.post_b)
clearance(main, case, min: 1mm)
```

== What crossing a scale boundary needs

+ *Mating.* Connecting two connectors is a typed operation: the pair must be mechanically compatible (family,
  pin count, gender, keying), and the pin maps are composed (pin 1 of the plug meets pin 1 of the socket, mirrored
  where the family demands). After mating, the net on board A and the net on board B are one *system net*.
+ *Conductors as objects.* A system net is realized by a chain: copper, connector contact, wire, contact, copper.
  Each link is an object with properties (cross-section, resistance, rated current, length, color, label). The IR
  keeps the logical connection and the physical conductor apart, so the same net can be asked "what is connected"
    and "what does it consist of". The second question is a path query over the *realization graph* (track
    spans, vias, contacts, wires, cable cores and pass-through parts by meaning); the same query gives a board's
    xSignals (@prosi) and a cabinet's wire runs, with length and delay added per conductor.
+ *Cables and harnesses as modules.* A cable has parameters (cores, cross-section, shielding, length as a
  range) and two or more ends; a harness is a module of wires, splices, sleeves and connectors with its own
  flattened drawing. Flex and rigid-flex circuits are boards that also bend.
+ *Black boxes.* A scale above does not need the inside of the scale below. Every module exposes an *outer
  view*: ports, bounding body or 3D model, and summary properties (power draw, heat, weight, inrush current,
  mounting). A bought server, a display module or a drive exists only as an outer view; an own board has both and
  the tools link them (a hub, if built, would too). Opening a board from the device view is a navigation, not a different tool.
+ *Composition across repositories.* A device repository depends on board repositories through pinned versions
  (@language). The lock records which board revision goes into which device revision.
+ *Roll-ups.* Properties aggregate upward: power per rail, per feed, per phase; heat per enclosure and per room;
  weight per rack; cost per assembly; port and address counts. Aggregates are ranges like everything else.

== 3D at every scale

The renderer already builds one 3D scene (@view). Above the board it is used fully:

- Children are placed in space: boards on standoffs, devices on rack units or DIN rails, racks on a floor grid.
  Regular mounting systems (19-inch units, DIN rail, hole grids, cable trays) are parametric placement patterns.
- Enclosures and mechanical parts come in as STEP models and are bodies for collision and clearance checks.
- Cables are routed in 3D as curves between connector positions, optionally through ducts, trays or clips. Their
  length is *computed* from the route and feeds the cable's length interval, the voltage drop, the wire list and
  the BOM. Bend radius, fill level of a duct, and slack are constraints.
- Flex circuits are shown folded; the fold is a set of bend lines with radii on a flat board.
- The 2D/3D switch works at every scale; the 2D view above the board is a plan or elevation (panel layout, rack
  elevation, floor plan).

== Checks across scales

The checking framework (@verification) runs on system nets and roll-ups just as on board nets:

#table(
  columns: (auto, 1fr),
  [Scale], [Examples],
  [Device], [Connector pinouts match across boards; contact current rating against system-net current; voltage
    drop along cable and connector chain; signal budget of an interface across two boards and a cable (length,
    impedance continuity, delay); cable length against the 3D route; bend radius; collisions and clearances
    inside the enclosure; total power against supply; thermal budget.],
  [Cabinet], [Wire cross-section and fusing against load and length; selectivity of protective devices; terminal
    counts and bridging; duct fill; spacing and heat dissipation of gear; short-circuit rating.],
  [Installation / server room], [Load per circuit and per phase, phase balance; redundant feeds really separate
    (A/B paths share no element); UPS and generator capacity with margin; cooling load from summed dissipation;
    floor and rack weight; network port counts, link lengths against the medium's limit, fiber budget; rack unit
    and airflow conflicts.],
)

== Outputs per scale

Board: manufacturing data as before. Device: assembly BOM across boards, harness drawings, cable lists, exploded
3D, STEP of the whole assembly. Cabinet: circuit diagrams, terminal and wiring lists, panel layout, labels.
Installation: single-line diagrams, cable schedules, rack elevations, floor plans with routes, load and cooling
tables, labeling and patch lists.

== What the core must provide

#decision[Core and domain packages][The core knows no circuit board. Scales and media are provided by *domain
packages*: a library in Zap (connection kinds, properties, base components, rules) plus Rust modules for
realization, tools, views and input/output. "PCB" is the first package; "device" (mating, cables, harness, 3D
assembly), "cabinet" and "installation" follow and use the same interface.]

#table(
  columns: (1fr, 1fr),
  [Domain-neutral (core)], [Domain package],
  [Language: modules, parameters, ports, interfaces, scopes, units, ranges, collections, code mode, compiled modules],
    [Which kinds of connection exist and what "connected" means physically],
  [Elaboration, instance tree with paths, IR], [Vocabulary of properties (voltage, cross-section, rack units ...)],
  [Resolution: constraints, part selection, lock], [Catalogs and part data],
  [Geometry kernel and geometry solver, 2D and 3D], [Realization: layers and stackups (the PCB package's Rust part lives in `zap-solvers::pcb`), mounting, cable and wire routing],
  [Checking framework: rules, `check`, derivation, waivers, coverage, roll-ups], [Rule packages and standards],
  [Operations, editor server, sync, API, MCP], [Tools (track router, wire router, cable router)],
  [Storage on Git, diff, registry (a hub if built)], [Views, symbol standards, output formats],
  [Renderer (one scene, 2D and 3D)], [Presentation styles],
)

Provisions that follow, all cheap now and expensive to retrofit:

+ *Connection kinds instead of a built-in net.* `Net` is declared in the electrical library, not in the language.
  A connection kind defines which quantities are equal when ports are connected (across: voltage, pressure),
  which sum to zero (through: current, flow), and what conductors may realize it. The terminology follows
  Modelica. This also admits non-electrical media later.

  ```zap
  connection Net: electrical { across voltage: Voltage, through current: Current }
  connection Fiber: optical { field wavelength: Length, field mode: FiberMode }
  connection Pipe: fluid { across pressure: Pressure, through flow: VolumeFlow }      // possible, not planned
  ```

+ *Connection and conductor kept apart* in the IR (above).
+ *Geometry in 3D from the start.* Every module has a spatial coordinate system; sketches lie on planes in it.
  The board is the special case "planes with height".
+ *Outer view on every module* (above), so large designs load without their insides.
+ *Never forcibly flatten the hierarchy.* Repeated instances are a reference plus a transform. A room with 200
  identical servers, or a chip with a million identical cells, stays small.
+ *Views as an extension point.* The schematic view draws any symbol standard; packages add their own views
  (harness drawing, terminal diagram, rack elevation, floor plan).

== Scope

#table(
  columns: (auto, auto, 1fr),
  [Area], [Status], [Remarks],
  [Board], [built first], [Everything in the chapters before.],
  [Device: multi-board, cables, flex, harness, enclosure in 3D], [in scope, second], [The step Altium also takes
    (multi-board assembly, harness design); needs mating, conductors, 3D cable routing, STEP.],
  [Control cabinet, machine electrics], [in scope, third], [Very good fit; needs reference designation per
    standard, vendor catalogs, wire routing in ducts, PLC I/O assignment.],
  [Electrical installation, server room, data center], [in scope, fourth], [Needs a floor plan as reference
    (import suffices), route planning on trays, national standards, network and power topology views.],
  [FPGA], [attached], [Pin assignment, bank voltages, constraint files for vendor tools, HDL modules wrapped as
    components. Zap does not replace Verilog/VHDL or synthesis.],
  [Chip, analog and full custom], [possible later], [Parametric cells are parametric footprints; needs
    extraction, simulation in the loop, GDSII/OASIS.],
  [Chip, digital], [attached], [Synthesis and place-and-route are a world of their own; attach, do not rebuild.],
  [Fluids (heating, hydraulics, pneumatics)], [possible later], [The connection-kind mechanism admits them;
    nothing is planned.],
  [Mechanical CAD (solid modeling)], [possible later, staged], [See @solid. For now: 2D sketches and 3D
    visualization; enclosures are imported as STEP.],
  [Architecture], [out of scope], [Buildings are imported (floor plans, building models) and used as references.],
)


#risk[Breadth][Every scale has its own standards, catalogs, exchange formats and habits; adoption fails on those,
not on the core. The scope above is the target of the architecture, not of the first releases. Two guards: a
scale is only started when the one below is at level B (@gap), and a tiny device and cabinet design lives in the
core's tests from day one, so board-only assumptions cannot creep into the core.]

#open[Name and positioning]["ZapDesigner" and "Zap" carry everything electrical at any scale. The pitch changes
from "a better PCB tool" to "one tool for electrical design from pad to plant"; decide which one leads when going
public.]

