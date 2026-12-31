#import "lib.typ": *

= Producing: intent, targets, contexts <production>

Designing one board is the simple part. The hard part starts when design intent meets sourcing, a specific
factory, money, stock on the shelf and a released revision that must not move. This chapter extends the model
upward so that those forces are stated in the same language, resolved by the same machinery, and produce
changes that are deterministic and explainable.

The whole chapter rests on four ideas:

+ A requirement says what *must* hold, what is *preferred*, and *why* (@intent).
+ Factories and stock are values; a design is resolved *for a target* (@target).
+ What a design is built with is stated in a *context*, in the same language as the design (@build).
+ Expensive decisions are solvers with pinned results that run in their own run class, and each context states what is
  allowed to change (@stages, @change).


== Targets: the factory is a value <target>

What a fabricator can do is data with the same shape as everything else: a value of the struct `FabProfile` in `std::fab`.
A context names it, and a project can derive its own:

```zap
use std::fab::*

let house = JlcpcbStandard4L with {
  min_track: 0.127mm,                     // what we allow ourselves, above what the fab can do
  min_clearance: 0.127mm,
  via_drill: 0.3mm,                       // the default of routed vias
}

context Series {
  root: Main()
  target: house
}
```

A target enters a design from above, and does three things:

- *It narrows.* Its limits are checked by the design rules (@verification): a via the factory cannot drill is an error
  in that context and no other.
- *It gives defaults.* Track width, clearance and via size of routed copper where the layout states none, and the mask
  expansion and silkscreen of generated footprints.
- *It is readable by checks.* A `check` with a parameter `target: FabProfile` is given the context's target.

Because the target is an ordinary input, purity holds (@levels): the same design and the same target give the
same result. The layers of a board are not part of it: a board owns its stackup (@layernames), and a target that does not
offer it is a finding. A design that differs per factory (two or four layers) takes the choice as a parameter, which the
context sets in `root: Main(layers: 4)`.

The profiles of std are `JlcpcbStandard2L`, `JlcpcbStandard4L`, `OshparkStandard`, `PcbwayStandard` and those of the HDI
and flexible processes: minimum track and space, drills, annular rings, via drill and ring, hole to hole, copper to edge,
mask expansion and dam, silkscreen width and clearance, board thickness and copper. JLCPCB's trace and space, drills and
rings are checked against its published capabilities (through secondary sources, 16 December 2026); other values are
conservative estimates, and `zap drc` lists what is unverified. The profile follows from who makes the boards in the stage `fab`, and a stated one of another maker is an error (`stage.target`). What a fab charges is a `quote`, not a
part of the target (@nextprod), and stock is the supply stack of a context, drawn from per production stage (@nextlibs).

== Contexts, panels, campaigns <build>

The hierarchy continues above the board with the same constructs.

#table(
  columns: (auto, 1fr, 1fr),
  [Level], [Is], [Decides],
  [Design], [The board or device, with open fields and choices.], [What must hold.],
  [Context], [A root with its arguments, a target, stages, a quantity, supply and selection, designators, a base, and
    patches. An edition, a prototype and a series are contexts.], [Which product; which parts, which geometry where the
    design left room.],
  [Panel], [A module of kind `panel` that places boards; a context uses it as its root.], [Nesting, rails, tabs,
    fiducials, tooling, coupons.],
  [Campaign], [`campaign([Proto, Series])`: contexts that are bought together.], [One part selection over the summed
    demand.],
)

```zap
context Default {
  root: Main()
  target: JlcpcbStandard2L
}

context Proto extends Default {
  quantity: 10 | 30
  plan_quantity: 10
  stages: [
    fab(Jlcpcb),
    smt(Jlcpcb, side: top, parts: all - [j_uart]),
    hand(InHouse, parts: [j_uart]),
  ]
  supply: [shelf("lab-berlin"), jlcpcb]
}

context Series2027 extends Default {
  root: Main(edition: Pro)
  quantity: 5000
  base: release("v2.3")
  allow: Sourcing
  override r_sda { value: 2.2kΩ ± 1% }
  override j_debug { fitted: false }
}

let q1 = campaign([Proto, Series2027])
```

- *A context wraps the design.* It names the root, supplies the target and may patch the result for that factory or
  edition (@patches): a local substitute, a part that is not fitted (@notfitted). The design itself stays untouched and
  portable. `extends` starts from the fields and patches of another context.
- *A variant is a context.* `zap check --context both` checks each context of a campaign, `zap check --all-contexts` every
  one of the project; a finding that not all of them have names those that do. What `fitted: false` leaves out has no
  model in a simulation, and its asserts are not judged. `zap diff --view --from-context Proto --to-context Series2027` draws
  and lists what two variants differ in. The drawings and the KiCad board mark a part that is not fitted; the copper keeps its
  pads, and nobody is numbered anew.
- *A panel is geometry like any other.* Tabs, mousebites, V-score lines, rails, fiducials, tooling holes and
  coupons are library modules built from shapes (@sketch) and constructed, not drawn (@construct). Mixed panels (several
  different boards) are a panel with several boards. A panel that the factory cannot break apart is a finding.
- *A campaign pools demand.* Selection (@selection) runs once over all its contexts, so a reel is shared
  across boards, a price break is reached jointly, and stock on hand is spent where it avoids a purchase.
- *Stages say who does what.* `fab`, `smt`, `tht`, `hand`, `test` and `ship`, each with its provider, its parts and where
  they come from (@nextprod). A fitted part that belongs to no assembly stage, or to two, is a finding.
  Which service assembles follows from the stage: at JLCPCB the economic one where it does the work, else the standard one, or the
  one a stage names (`smt(Jlcpcb, service: JlcpcbStandardAssembly)`). Its limits are data in `std::fab` with the page and day each
  was read.
- *A set of parts is named in one way*, in `parts:`, in an `override` and in a `let` of the context: a component means its
  instances, `+`, `-` and `&` join sets, and `ch.c_amp` is that part of every channel, as `ch[0].c_amp` is that of the first.

== The sourcing solver is a port <solverport>

Selection is a well-defined function, so it is an interface that can be replaced, tuned or written by a
company for its own rules (@ports).

#table(
  columns: (auto, 1fr),
  [Input], [Content],
  [Demand], [Per context: every instance with its must, prefer and origin layers, quantities, and the groups
    that must or must not share a part.],
  [Candidates], [For each requirement the parts that satisfy *must*, with their verified alternates and
    structural arms.],
  [Supply], [A dated snapshot: offers with price breaks, stock and lead time; stock on hand, reserved and on
    order from the ERP; the line's loaded parts.],
  [Constraints], [From the target and policy: feeder count, maximum number of distinct parts, package limits,
    approved lists, minimum number of sources.],
  [Objective], [The one objective type of all solvers (@objective): money plus weighted scores.],
  [Previous solution and allowed change], [The lock and the context's change class (@change).],
)

#table(
  columns: (auto, 1fr),
  [Output], [Content],
  [Assignment], [Primary part and ranked alternates per instance; chosen arm per open choice; values chosen
    inside ranges.],
  [Purchase plan], [What to buy where, what to take from stock, remainders.],
  [Cost and risk], [Totals with a breakdown; single-source and lead-time exposure.],
  [Explanations], [Per decision: candidates, what removed them, margin to the runner-up.],
  [Advice], [Design changes that would help, see below.],
  [Bound], [How far the result may be from the best possible, when the solver stopped on a budget.],
)

The default solver is ours. A context configures it (`Selection`, @selection); behind the port a company can replace it or wrap it to add rules
("never mix date codes on safety parts"). Every solver must
be deterministic for a given input, which is what lets its result be pinned and reviewed. ERP systems,
distributor data and the assembly house's stock list are adapters of the supply port; writing back (a purchase
requisition, a reservation) is an explicit export, never a side effect of resolving.

The adapters are a recorded snapshot, JLCPCB's official API, Mouser, DigiKey and Nexar, each with a key of the user
from the environment; who has a key is asked. JLCPCB's website is not: its terms allow no commercial use. The snapshot of a layer is
`supply/<layer>/<date>.json` in the project, the pinned result `zap.lock/select/` (format in @parts), and `zap supply price`
prices the lock for N boards from the two: part, SKU, ordered quantity after minimum order, unit and extended
price.

The first solver is the port `Selector` in `zap_solvers::supply` with a deterministic default (`Greedy`): the
demand is every part instance with the parts that satisfy its must layer and their preference scores; the
objective, in money for the whole build, adds the price at the pooled quantity (price breaks reached
jointly), a penalty for thin stock, the preference points lost, a cost per distinct part, fees per offer
attribute (JLCPCB's extended-part fee); parts on a shelf of ours cost nothing to buy. It starts greedily with the most constrained instance and
improves by moving one instance, or every instance of a part, to another part, so instances share a part
when the saved part outweighs the price. Locked parts are kept and attract others. Selection then feeds back
(phase 3): the chosen parts' fields narrow their instances (origin `target`), elaboration runs again through
the `Verifier` port, a choice that makes a check fail is excluded and selection runs again, and an alternate
is recorded only when the checks hold with it in place. 
`zap select [--explain INSTANCE]` shows the assignment or one decision (candidates, what ruled them out, cost
against the others, verified and rejected alternates); `zap lock --update` reports each changed part as
`sourcing`, `drop-in` (same footprint, fields within the old part's), `compatible` (fields changed, checks
hold) or `breaking`, and `--allow CLASS` refuses to write a lock with more change. Lead time, advice and a bound on the gap
are not built yet.

*Advice instead of silent change.* The solver sees what the designer does not: which single bound makes a
part expensive. It is to return advice as proposals in the sense of the agent workflow (@sessions), each with the
bound, its origin and the effect:

- "`c14.v_rated >= 25V` (a `default` of the company context) excludes the 16 V part already used 31 times; the rail
  is 5 V. Relaxing saves one reel and 1.2 ct per board."
- "`r7`, `r9`: 9.76 kΩ is used nowhere else; 10 kΩ lies within the derived range of the divider if `r8`
  becomes 20.5 kΩ."
- "Switching `rail3v3` to the `Ap2112` arm removes the only part with a 26-week lead time."
- "At `EmsPartner6L`, 0.25 mm vias fall into a higher price class; 0.3 mm fits everywhere except `u3`
  fanout."

Advice only ever targets soft origins by default (defaults, preferences, open choices); firm bounds are
reported as the cause but not proposed for change unless asked. Accepting advice is a normal source edit.

== Run classes: not everything runs in the hot loop <stages>

Should the BOM be a module? In spirit yes, it is a pure function of its inputs; in execution no, because a
module is evaluated on every edit and a sourcing run is not something to repeat on every mouse move. The
answer is a third execution class with the same purity rules. These classes are the *run classes* of
@runclass (live, background, explicit); "stage" is reserved for production stages (fab, SMT, hand,
@nextprod).

#table(
  columns: (auto, 1fr, 1fr),
  [Run class], [Runs], [Examples],
  [Live], [On every edit, within a frame.], [Elaboration, field propagation, geometry solving of what moved,
    designators, checks on what changed.],
  [Background], [Automatically after edits settle, cancellable, results appear when ready.], [Pours and full
    DRC (derived queries), placement and schematic arrangement (solvers, least change), tests of changed
    blocks.],
  [Explicit], [Only when asked or in CI; result pinned in the lock.], [Part selection, campaign sourcing,
    panel layout, autorouting, quotes, long simulations, anything with a time budget.],
)

A solver in the explicit run class is declared, typed and pure: inputs (including data snapshots by
checksum), a solver, an output, stored in the lock with the hash of its inputs (@pinlock). When the inputs
change, the output is not silently recomputed; it is marked *stale*, the editor shows what depends on it, and
the live classes keep working with the stale result until someone runs it. Live and background solvers
instead re-solve with least change; the per-solver table is in @runclass. Regenerating and locking in are the
same mechanism: "lock" simply means the change class forbids re-running (@change).

== What may change <change>

A released board must not acquire a different footprint because a price moved. Every context states how much
it may differ from its base, a release (`base: release("v2.3")`), as a class of allowed change (`allow: Sourcing`):

#table(
  columns: (auto, 1fr, 1fr),
  [Class], [May change], [Typical use],
  [Frozen], [Nothing. The lock is replayed; missing parts are an error.], [Rebuilding a released revision.],
  [Sourcing], [Supplier, and manufacturer part among verified drop-in alternates. No geometry, no values.],
    [Series production.],
  [Value], [Also values inside their ranges and footprint-compatible alternates on the same land pattern.],
    [Running change without re-qualification of the board.],
  [Geometry], [Also regenerated footprints, via sizes, pours and panel, inside each block's declared
    envelope; routing kept where still valid.], [A second factory.],
  [Structural], [Also arms of open choices, layer count, anything the design left open.], [Prototypes, early
    design.],
)

- The class is checked, not trusted: after resolving, the tool compares against the base and reports any
  difference above the allowed class as an error with the cause.
- Classes can be set per block: `allow(radio, Frozen)` is a fact in a context or a module (a
  certified radio section inside an otherwise free board), and the strictest class that applies wins; `sealed`
  (@override) is the author's side of the same idea.
- Results are pinned per subject and input, not per context (@pinscope): the prototype may drift on its own
  entries while the series, whose inputs did not change, keeps the released ones.
- A release is a tag plus the lock; `base: release("v2.3")` makes a later build a controlled delta from it,
and the delta is a readable report: which instances changed part, which geometry moved, why. `zap check`, the
  editor and the language server compare with the tag and report `change.class` where more changed than is allowed
  (section 10.6 of the specification).

== How the pieces resolve together

One pass, from intent to factory files:

+ *Elaborate* the design with the target as input; open choices stay open.
+ *Propagate* fields: must-bounds narrow, preferences and origins travel along.
+ *Select* per context or campaign through the solver port, within the allowed change class; pin the result.
+ *Rebuild* what selection decided: footprints of chosen parts, arms of choices, values. Bounded rounds, as
  for `resolved` parameters (@levels).
+ *Construct* geometry that depends on it: copper, panel.
+ *Check* everything per context: requirements, DRC against the target, tests per verified alternate, change class.
+ *Emit* outputs per context: manufacturing data, BOM views, purchase plan, delta report against the base.

*Silkscreen ends at the board.* The body of a connector at the edge stands beyond the board, and so would the lines of its
footprint. They are cut at the outline and at cutouts, half a line before the edge, in the files, in the rule check and in the
board view alike. The KiCad export keeps the footprint whole.
The same lines give way to the solder mask openings of other parts, by the distance that designators keep from pads
(`trim_silk`, once per finished board, kept in `Board::silk_gaps`): two parts may stand so close that the outline of one runs
past the pad of the other. A part's own pads are the matter of its footprint. Where less than half of the mark at pin 1 is
left, `board.pin_mark_cut` says so, for then nobody sees on the board how the part is turned. A footprint has no name for that
line; it is the one that reaches beyond the others at pad 1 and has no mirror image.
*Reference designators and the first order.* Identity stays the instance path; a reference designator
(`R1`, `C12`, `U3`, `FB1`, `H1`) is a rendering of it in a scope for a role (@nextctx), numbered per prefix and pinned in
`zap.lock/designators/`. Every pinned designator whose part still exists with the same prefix is kept, and new parts get
numbers above the highest ever given, so an edit renumbers nothing and a removed part's number is not reused. The prefix
comes from the part's symbol, else its package, else its module's name. A context chooses the policy, and on a panel with
several boards the numbers of the assembly may differ from the printed ones. Schematic, board view, inspector, silkscreen (a stroke font, placed clear of mask openings,
courtyards, the lines of other parts and the edge by the target's silk rules, 0.5 mm from the next designator in its line and
0.3 mm from one above or below, or left to the assembly drawing with `board.legend_omitted`), BOM and placement file all use it. `zap export --fab --assembly jlcpcb` adds
JLCPCB's BOM (`Comment, Designator, Footprint, LCSC Part #`, the LCSC number being the locked offer's SKU),
its CPL (`Designator, Mid X, Mid Y, Layer, Rotation`, the part origin, which is the body center for every
generated family, and the rotation plus a per-family offset), top and bottom assembly drawings and a zip of
only the Gerbers and drill files. The rotation offsets (SOT-23 family 180°, SOIC/QFN/SSOP/DFN 270°) are a
community table, not JLCPCB's: each placement is checked in JLCPCB's placement preview before an order is
confirmed. A part without an LCSC number refuses the export (`fab.not_assembled`), unless a stage by hand takes it.

The stages of a context say who places a part (@nextprod). `zap export` writes a directory for each
assembly stage beside the fab folder, with only its parts: `smt/bom.csv` and `smt/cpl.csv` (JLCPCB's formats where JLCPCB
does it), `hand/bom.csv` and `hand/sheet.pdf`, the board with the parts to solder drawn out and a table of what goes where, by
the designators printed on the board. Together they are the parts list. A part in a stage that orders it, without a
number to order it by, refuses the export: `fab.not_assembled` names it. Offers come from the layers of the context's `supply`,
`supply/<layer>/<date>.json`: `zap supply fetch` writes the public ones, `zap supply import list.csv --layer shelf/lab-berlin`
or `--layer jlcpcb_private/account` reads a list somebody has. Which layers a stage uses follows from its `stock`. A fetch asks for what every context of the project has chosen, for the parts the designs name
and for up to 12 candidates of each passive. It then says which chosen parts have no offer any more, or too few pieces, and
what would replace them, with the command that does it; `zap lock` says the same. Where a chosen part gets no answer at all, no
file is written, so that no part loses its order number to a bad connection.

*Ready to order.* `zap ready` says in one answer whether a context can be ordered: exit code 0, or 1 with the reasons.
Each names the part, net or place, why it blocks and what to do. It adds no rule of its own. It judges what the checks, the
lock and the export find by whether it keeps the board from being right, not by its severity: an unverified limit of the fab is
information in `zap check` and blocks an order. What a person should have seen is listed apart and does not block. The panel
_Ready_ of the editor and the query `ready` of MCP show the same (section 10.7 of the specification).

*Release.* `zap release v2.3` makes the files of a ready context from the last commit, writes the checksums of all that went
in and came out to `releases/v2.3.toml`, and tags it once everybody in `[approvers]` of `zap.toml` has signed.
`zap release v2.3 --verify` builds the tag again and compares (section 10.9 of the specification).

#risk[The model is rich; the first version must be small][All of this is one mechanism (fields with must,
prefer and origin; targets as input; solvers with pinned results), but each part can absorb unlimited work:
cost models, ERP adapters, nesting, campaign optimization. Order of building: intent layers and origins with
the resolver; one target with capabilities as bounds; contexts with change class and pin files (@pinlock); the solver
port with the simple greedy solver; panels as modules. Cost functions, campaigns, ERP and advice follow
when a real production run asks for them.]
