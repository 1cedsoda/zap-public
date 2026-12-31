#import "lib.typ": *

= Import, export, conversion <interop>

== Principle

Every foreign format is read into the Zap IR and written from it. Converting between two foreign formats is thus
read plus write (`zap convert a.PcbDoc b.kicad_pcb`), without a project of our own.

```
 KiCad  Altium  Eagle  Gerber  atopile ...          KiCad  Altium  Gerber  IPC-2581  ODB++  STEP ...
    \      |      |      |       /                     \      |       |        |       |     /
     +---- reader per format ----+        Zap IR        +------- writer per format --------+
                 |                                                   ^
                 v                                                   |
        "lifting" to Zap source  --->  project  --->  compiler ------+
```

== Import in two steps

+ *Faithful.* The reader (a format of `zap-io`, @crates2) produces facet data that reproduces the original
  completely: every track, every zone, every property. Unknown content is carried along as raw data and emitted
  again on write-back.
+ *Lifting.* Zap source is produced from the flat facet data. The sheets of KiCad and Altium become modules with
  typed ports, repeated ones arrays, buses and harnesses ports of their own; the nets are compared before
  anything is written. Lifting is a transaction (@transactions) that writes source (modules with facet files,
  port blocks, `place(..)` and `track(..)`) through `zap-session`, with the same write-back as the UI: first
  literally (every instance on its own, fixed coordinates), then step by step idiomatically, as refactorings the
  user or an agent confirms one by one: global net names become ports and interfaces; repeated blocks become a
  module with instances;
  parts with a value field become parts with constraints; footprints become parametric families; rules become
  `check` modules (@rulesinzap). Each refactoring is an ordinary transaction: undoable, and a proposal when an
  agent makes it (@agentsession).

The import is verifiable: the facets rebuilt from the lifted source are compared with the ones the reader
produced (same nets, same geometry within tolerance). Every refactoring has to pass this check.

== Formats

#table(
  columns: (auto, auto, auto, 1fr),
  [Format], [Read], [Write], [Remarks],
  [KiCad 6 to 10 (`.kicad_sch`, `.kicad_pcb`, `.kicad_sym`, `.kicad_mod`, `.kicad_pro`)], [P1], [P1],
    [Text format, well documented. First target, also as a test oracle via `kicad-cli`.],
  [Altium (`.SchDoc`, `.PcbDoc`, `.SchLib`, `.PcbLib`, `.PrjPcb`, `.IntLib`)], [P1], [P2],
    [OLE container with partly binary records. `zap import altium` reads projects, sheets and boards, `zap library add --from` symbols and footprints; `.IntLib` not yet; writing first in the
     ASCII format, binary later.],
  [Gerber RS-274X/X2/X3, Excellon], [P1], [P1], [Writing for manufacturing. Reading as copper geometry; with X2
    attributes and IPC-D-356, nets and pads can be recovered (see below).],
  [IPC-2581 (DPMX)], [P2], [P1], [Open standard, one XML file with stackup, netlist, BOM.],
  [ODB++], [P3], [P2], [Required by many fabs.],
  [Eagle (`.sch`, `.brd`, `.lbr`), EasyEDA], [P2], [no], [XML resp. JSON; many legacy projects and libraries.],
  [OrCAD/Allegro, PADS], [P3], [no], [For teams migrating from large companies; large effort.],
  [atopile, tscircuit (Circuit JSON)], [P2], [P2], [Bridge to the other code-based tools.],
  [Netlists (SPICE, EDIF), Specctra DSN/SES], [P2], [P1], [Simulation and external autorouters.],
  [STEP, IDF/IDX, DXF, SVG, PDF], [P2], [P1], [Mechanical exchange, drawings, documentation.],
  [BOM (CSV, XLSX), placement (pick-and-place), IPC-D-356], [no], [P1], [Manufacturing and purchasing data.],
)

P1 = part of the first productive state, P2 = after that, P3 = on demand.

== Gerber as input

Gerber contains images, not a circuit. The import is valuable anyway: legacy stock without source data,
manufacturing checks, reproduction.

+ Detect layers (file names, X2 attributes), assign drill data, union copper into polygons.
+ Compute connectivity across layers and drills: this yields nets without names.
+ Detect pads (flashed apertures, mask openings), group them into footprints, match against the library.
+ Enrich with additional data where present: IPC-D-356 (net names), placement file (part positions), BOM.
+ Result: a project with a layout and a flat circuit that can be arranged into a schematic by hand or by an
  agent.

The same reader serves as a *Gerber viewer* and for the comparison "generated manufacturing data against design".

== Losslessness and limits

- What Zap can express and the target cannot (constraints, parametrics, scopes) is computed on export and written
  flat; nets get unique names from their paths.
- For the way back, the export writes paths into user fields of the target format, so a re-import finds the
  mapping again (important when working with contractors who use KiCad or Altium).
- Every exporter reports what is lost.

== Testing

A collection of open projects per format (KiCad demos, open hardware with Altium sources). For each: read, write,
read again, compare the IR; additionally compare the generated Gerbers against those of the original tool where
it runs headless.
