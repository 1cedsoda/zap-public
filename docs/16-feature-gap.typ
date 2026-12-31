#import "lib.typ": *

= What is missing to replace Altium <gap>

The chapters before describe what ZapDesigner does differently. This chapter lists what a professional tool must
be able to do on top. "Does the concept carry it?" says whether the architecture absorbs the feature without a
rebuild. Level: A = needed for first productive use (simple to medium boards), B = needed for professional
teams, C = needed for full Altium parity. "State" says whether it is built.

== Schematic

#table(
  columns: (1fr, auto, 1.3fr, auto),
  [Feature], [Level], [Does the concept carry it?], [State],
  [Hierarchy, multi-canvas, multi-channel], [A], [Yes: modules are canvases, arrays and patterns repeat them;
    pages exist only in documents.], [built],
  [ERC with pin types, driver conflicts, open pins], [A], [Yes, through the electrical attributes of ports.],
    [built],
  [Extended ERC: voltage ranges, levels, current budget per rail], [B], [Yes, intervals in interfaces.],
    [built],
  [Buses and harnesses], [A], [Yes, interfaces and arrays.], [built],
  [Variants (population, values, alternates)], [B], [Yes, contexts with not-fitted parts and value
    overrides.], [built],
  [Automatic designators, stable renumbering], [A], [Designators per context, role and scope, recorded in the
    lock file.], [built],
  [Cross-probing schematic, layout, source], [A], [Yes, through paths and provenance.], [built],
  [Schematic PDF with bookmarks, net references, title block], [A], [Typst documents fed with design data
    (@prior).], [built],
  [Drawing frames, company templates, symbol styles (IEC/ANSI)], [B], [Frames are Typst templates; symbols are
    parametric.], [built],
)

== Board

#table(
  columns: (1fr, auto, 1.3fr, auto),
  [Feature], [Level], [Does the concept carry it?], [State],
  [Interactive router with push-and-shove and walkaround], [A], [Largest single effort in the whole project.],
    [built],
  [Differential pairs, length tuning, meanders], [B], [Rules from interfaces.], [built],
  [Signal groups across parts (Altium: xSignals), topologies], [C], [Net paths in the IR.], [built],
  [Copper zones with priorities, thermal reliefs, island removal], [A], [`zap-geom`.], [built],
  [Stackup management, impedance profiles], [B], [The board module owns its stackups; calculator simple, field
    solver attached.], [built],
  [Blind, buried and micro vias, via-in-pad, back-drilling], [B], [Via styles in the stackup model.], [built],
  [Rigid-flex, multiple stackups, bend lines], [C], [Regions with their own stackup.], [built],
  [Teardrops, via fences, via stitching, shielding], [B], [Derived generators over lattice patterns.], [built],
  [Online DRC and batch DRC], [A], [Incremental queries; structure in @verification.], [built],
  [Tabular rule management (Altium: Constraint Manager)], [B], [A view onto check modules.], [open],
  [Regions and rooms, placement aids, auto-placement], [B], [Rooms are modules with their own layout.],
    [built],
  [Pin and gate swapping with back-annotation], [B], [The solver proposes, accepting writes the source.],
    [built],
  [Panels, embedded boards], [B], [Panel as a module kind with its own layout solver.], [built],
  [Test points, fiducials, silkscreen checks], [A/B], [Generators and DRC rules.], [built],
  [High voltage: creepage and clearance], [C], [Rules over surface paths.], [built],
  [Wire bonding, chip-on-board, embedded parts, printed electronics], [C], [Open.], [open],
)

== 3D and mechanics

#table(
  columns: (1fr, auto, 1.3fr, auto),
  [Feature], [Level], [Does the concept carry it?], [State],
  [2D/3D switching in the same view, part bodies, measuring and placing in 3D], [A], [One scene, two cameras
    (@view).], [built],
  [STEP export of the populated board, STEP import for bodies and enclosures], [A/B], [Export by our own writer
    (`zap_io::step`, built); import through OpenCascade in a separate process behind a `CadKernel` port.],
    [built],
  [Collision check against the enclosure], [B], [Yes.], [built],
  [Two-way sync with mechanical CAD (Altium: CoDesigner)], [C], [Outline and holes are parametric; exchange via
    IDX, changes arrive as proposals.], [built],
  [Multi-board assemblies, harness design with drawing], [C], [System as a module; harness as its own view.],
    [device and cabinet in the corpus: mating, cables, breakers, wiring and cable lists; rest -],
)

== Library and supply chain

#table(
  columns: (1fr, auto, 1.3fr, auto),
  [Feature], [Level], [Does the concept carry it?], [State],
  [Standard library: passives, discretes, connectors, common ICs], [A], [Legwork; import from KiCad libraries as
    a head start.], [built],
  [Footprint wizard per IPC-7351], [A], [It is the library itself.], [built],
  [Symbol and footprint generation from a datasheet], [B], [Agent plus generators; mechanical verification.],
    [built],
  [Part search with price, stock, lifecycle], [B], [Integration of distributor APIs; legal and commercial terms
    to be clarified.], [built],
  [Company catalog with approval status, preferred parts, blocks], [B], [Layered libraries with rules for the
    resolution.], [built],
  [Where-used, consequences of discontinuation], [B], [A query over the project and its dependencies.],
    [built],
  [Integration with PLM/ERP], [C], [API.], [open],
)

== Simulation and analysis

#table(
  columns: (1fr, auto, 1.3fr, auto),
  [Feature], [Level], [Does the concept carry it?], [State],
  [SPICE simulation from the circuit], [B], [Tests in the language; ngspice out of process behind the simulator
    port; models come with parts (@testing).], [built],
  [Operating point and range checks], [A], [In the core, from intervals.], [built],
  [Tolerance and worst-case analysis], [B], [Partly falls out of the interval arithmetic by itself.], [built],
  [Impedance calculator, current capacity, voltage drop], [B], [Formulas in the standard library.], [built],
  [Signal integrity, crosstalk, power delivery network (PDN)], [C], [Export to third-party solvers, own later.],
    [built],
  [Thermal, EMC check rules], [C], [Rule-based first.], [open],
)

== Outputs and manufacturing

#table(
  columns: (1fr, auto, 1.3fr, auto),
  [Feature], [Level], [Does the concept carry it?], [State],
  [Gerber X2/X3, Excellon, placement data, BOM], [A], [Yes.], [built],
  [IPC-2581, ODB++, IPC-D-356], [B], [Yes.], [built; ODB++ needs a licence from Siemens],
  [Output jobs as configuration (Altium: OutJob)], [A], [Contexts; `zap export --context`, runs in CI.], [built],
  [Fabrication and assembly drawings (Altium: Draftsman)], [B], [Typst templates with embedded views and
    dimensions; laborious.], [built],
  [Fab profiles with DFM check, quoting, ordering], [B], [Fab limits as rules, quotes behind a provider port.],
    [built],
  [Release management with approval and revisions], [B], [Git tags with a manifest and signed approvals.],
    [built],
)

== Tooling and operation

#table(
  columns: (1fr, auto, 1.3fr, auto),
  [Feature], [Level], [Does the concept carry it?], [State],
  [Keyboard-driven operation, command palette, customizable shortcuts], [A], [Every action is a named
    command.], [built; own shortcuts open],
  [Selection filters, find-and-change by properties (Altium: Find Similar, PCB Filter)], [A], [Queries over the
    design, the same as in API and rules.], [built],
  [Complete undo, crash safety, autosave], [A], [Transactions in one journal; write-through to disk.], [built],
  [Scripts and extensions], [B], [WebAssembly modules with the operations API.], [built],
  [Built-in code editor with language features next to the views], [A], [Yes.], [built],
  [Measuring, dimensioning, section view, layer sets, single-layer mode], [A], [Yes.], [built; section view open],
  [Permissions, single sign-on, audit log, self-hosting], [C], [Self-hosting through the compose setup;
      participant rights and scoped tokens per session; single sign-on and an organisation-wide audit log would
      need the postponed hub.], [rights and scoped tokens built; the rest open],
  [Accessible, translatable UI], [B], [Extra effort with a self-drawing Rust UI (AccessKit).], [built],
  [macOS and Windows], [A], [Same GPUI client on every platform.], [built],
)

== The big chunks

Ordered by effort and risk, what decides success:

+ *Interactive router.* Years of polish in established tools. Without a good router no professional switches.
+ *Geometry kernel* (robust polygon operations, zone fill, clearance checking in nanometers).
+ *Write-back from the UI into source* in all cases from @architecture, without it feeling alien.
+ *Library.* A tool without parts is empty.
+ *Altium import at production quality.* The road customers arrive on.
+ *Trust in the manufacturing data.* Every error here costs customers real money; hence comparison tests against
  reference tools and an independent Gerber read-back in CI.
