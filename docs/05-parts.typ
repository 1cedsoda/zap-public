#import "lib.typ": *

= Parts, alternates and the BOM <parts>

A design talks about parts at several levels of abstraction, from "some 10 kΩ resistor" down to "reel 4711 from
this distributor". How those levels relate decides whether a design survives a shortage, a second source or a
change of assembly house. It starts from generic parts and the levels of a part description, and builds on narrowing (@refine).



== Generic and concrete: constraints instead of part numbers

A part is determined exactly as far as its constraints determine it. There is no difference in kind between "a
generic resistor" and "this Vishay part", only in the number of free quantities.

```zap
let r1 = Resistor(value: 10kΩ ± 1%) { a: x, b: y }                       // maker, package, power open
let r2 = Resistor(value: 10kΩ ± 1%, package: Chip(I0402), power_rated: >= 100mW) { a: x, b: y }
let c1 = Capacitor(value: 100nF ± 20%, v_rated: >= 2 * rail.voltage.max, dielectric: X7R | X5R) { a: x, b: y }
let u1 = Ap2112k33() { vin: v5, vout: v3, gnd: gnd, en: v5 }             // fully determined: one part number
```

*Resolution* looks, for every instance, for a part from the approved sources (the project, its packages, the part
families, the offers of the context) that satisfies all constraints, and pins the result in `zap.lock/select/`, one file
per root:

```toml
# Chosen by `zap solve`, kept until its inputs change; commit it.
solver = "select"
version = 1

[[pinned]]
used_by = ["Proto", "UsbOnly"]             # the contexts that share this choice
inputs = "d2a2310e6fad88aac2e20e10c9a7c0af"

[pinned.from]                              # what it was chosen from
boards = "10"
"layer jlcpcb" = "supply/jlcpcb/2026-12-16.json 2026-12-16 fnv1a64:4c3b455b6b37ff1e"
selector = "greedy"

# One line per instance in the file, broken here to fit the page:
#   asked     hash of what the instance asked for; differs when the instance changed
#   result    def, manufacturer, mpn, family, package, footprint, values
#     origin  curated (the instance names its part), family, open
#     offer   distributor, layer, sku, unit_price, currency
#     alternates   verified drop-in alternates, best first
#     reason  "shared with r_cc2; 0.0008 USD each for 20 at JLCPCB, in stock"
[pinned.items]
"r_cc1" = { asked = "fnv1a64:84e9a3ae957d8cb3", result = { def = "Resistor", mpn = "0402WGF5101TCE" } }
```

A part kept although it breaks a check (it is locked, or nothing else satisfies) is reported by `zap check` as
`lock.violated`. Selection and the alternates are in @solverport. Prices are decimal strings, entries are sorted by path,
and the same design against the same snapshot gives the same bytes. `lock.stale` (a warning) says that an instance changed,
appeared or went away since the choice, or that it was made for something else.

The lock is committed. A build only reads it and is therefore reproducible; parts are chosen when somebody asks
(`zap lock`, or `zap solve select`). If stock changes, the circuit does not change, only the lock, and that is visible in
the diff.

*What is bought has one name.* The part a design names is what its author asked for; the lock may have chosen a second
source of it. Every output that names a part (the parts lists, JLCPCB's comment, the sheet for the bench, STEP, the exchange
with mechanical tools, the data for documents, `zap query bom`) asks one function (`bought_as` in `zap-io`), which gives the
chosen part and only without one the named part. The named part is then an alternate of the line. Parts that are equal in the
design and were chosen differently are two lines. `tools/bom_check.py` holds exported lists against the offers by
order number alone, knowing nothing of `zap`, and stands in the `fab` gate. The symbol on the sheet and the inspector show
what the design states.
A package may stay open too. Then the footprint depends on the choice, and the layout around it is re-solved as far as it is described parametrically (@layout). Stated tracks keep their nodes and
their ends follow the moved pads; what no longer fits is listed for rework (@trackstorage).


== Symbol, footprint, part: the same mechanism

Following Horizon EDA the levels are separate, but each one is a module:

#table(
  columns: (auto, 1fr, 1fr),
  [Level], [Produces], [Example],
  [Symbol], [Schematic graphics with pin positions; a module of kind `symbol`], [`symbol Resistor`],
  [Package], [Pads, silkscreen, keepouts, 3D body; a module of kind `package`], [`Soic(8)`, `Chip(I0402)`],
  [Part], [A `component`: its ports are the pins, with requirements, provisions, the pin-to-pad map (`pads: {vin: 1,
    gnd: 2, ..}`), the part number and the datasheet], [`Ap2112k33`],
)

So a footprint is not a drawing but the result of a function, such as the IPC-7351 calculation from package
dimensions and density level. A hand-drawn footprint is the special case without parameters (@layout).


== From requirement to reel

#table(
  columns: (auto, 1fr, 1fr),
  [Level], [What it is], [Example],
  [1 Requirement], [An instance with fields narrowed as far as the circuit needs: the theoretical part.],
    [`Resistor(value: 10kΩ ± 1%, power_rated: >= 63mW)`],
  [2 Part family], [A parametric description of a manufacturer series: which combinations exist.], [Yageo RC
    series: sizes 0201 to 2512, E96 values, 1%],
  [3 Manufacturer part], [One orderable type with all fields fixed and a datasheet.], [`RC0402FR-0710KL`],
  [4 Offer], [A manufacturer part at a supplier: SKU, packaging, price breaks, stock, lead time.], [Reel of
    10 000 at distributor X, 1 200 in stock],
  [5 Company part], [An internal number with approval state, pointing at one or more manufacturer parts.],
    [`R-000123`, approved, two sources],
)

Levels 1 to 3 and 5 are components and values in the language. Level 4 is data that changes daily and never
enters the source; it reaches the lock only as the reason for a choice. Each level narrows the one above:
a manufacturer part *satisfies* a requirement if its fields lie within the requirement's fields, which is the
same check as every other in the system.

*A family is a file.* The series that ship with ZapDesigner (Yageo RC, Uniroyal, FOJAN FRL, Murata GRM, Samsung CL, Fenghua)
are TOML files in `crates/engine/zap-solvers/series/`, and a project adds its own in `series/<name>.toml`, without a release.
They come after those that ship, so a new one does not displace a part between equals; one with the name of a series that
ships takes its place. A file that cannot be read is the error `parts.series`.

```toml
format = 1
kind = "resistor"                       # or "mlcc", with `rating` in place of `size` and `grade`
manufacturer = "Acme"
series = "AR"
datasheet = "https://example.com/ar.pdf"
source = "datasheet"                    # "unverified" where nobody has compared it
number = "AR{size}{grade}-{value}"      # also {dielectric}, {voltage} and {tolerance} for capacitors; `*` is left open
value_code = "letter"                   # 4K7; "figures" is 4701, "thousandths" 270 for 270 mΩ

[[size]]
size = "I0603"
power = "100m"
v_max = "75"

[[grade]]
code = "F"
tolerance = "0.01"
series = ["E24", "E96"]
tcr_ppm = "100"
min = "1"
max = "10M"
```
== Four status ladders <ladders>

"Lifecycle" names three different things in parts work, and none of them says whether the rules can judge the part. They are
four separate fields with distinct names:

#table(
  columns: (auto, 1fr, 1fr),
  [Field], [Values], [Owner and source],
  [`maturity`], [`draft`, `released`, `obsolete`], [Ours: the design maturity of a part definition or a
    design, stated in source by the fact `maturity(..)`.],
  [`verification`], [`imported`, `checked`, `verified`], [Library provenance: how far a part's data was
    checked (@prolibs); stated in the part's `provenance(..)` fact. A release takes nothing that is `imported`.],
  [`market`], [`active`, `nrnd`, `last_buy(date)`, `obsolete`], [The manufacturer's status, from the supply snapshot.
    What a datasheet or a notice says is quoted in the source with its page, `market(nrnd, because: "ds page 1")`; the
    worse of the two counts.],
  [`limits`], [`unknown`, `catalogue("..")`, `datasheet("ds page 4")`], [Where was read what the part bears and needs, stated by
    the fact `limits(..)`. A part taken from a library says `unknown`. A supply pin without limits is told once for
    each component, and is not ready to order.],
)

A release context (`release: true`) rejects a part or design that is `draft` or `obsolete`, data that is not checked, and
a part that is `obsolete` on the market. What nobody states is told and blocks nothing: distributors often have no life
cycle data, and a rule that everything must be stated would only teach people to state it unread. A company part's
approval (level 5 above) is the `verification` of its definition plus the company's own approved lists.

== Stating what is acceptable

A design can pin a part as loosely or as tightly as the engineer intends, per instance:

```zap
let r1 = Resistor(value: 10kΩ ± 1%) { a: x, b: y }                        // anything that fits
let c1 = Capacitor(value: 1uF ± 10%, dielectric: X7R | C0G) { a: x, b: y }  // a choice left open
let u1 = Ap2112k33() { vin: v5, vout: v3, gnd: gnd, en: v5 }              // exactly this one, and its second sources
component R000123 = Resistor with { value: 10kΩ ± 1%, power_rated: >= 63mW }   // a company part, by its number
```

A concrete part names its number and where its data comes from. A part that can be bought in its place is a component of its own, with
its own number, limits and results, declared `for` it: the rules, asserts and tests run on the part that is chosen, not on the one the
design names. A second source that leaves out a limit the named part states is chosen only where the context allows it by name
(`selection: Selection { unrated: [..] }`).

```zap
component Tps7a20(
  part: PartId = PartId { manufacturer: "Texas Instruments", mpn: "TPS7A2033PDBVR", source: Datasheet },
  package: Package = Sot23(5),
  pads: {Pin: PadId} = { vin: 1, gnd: 2, en: 3, vout: 5 },
) {
  port vin: Net is Supply
  port vout: Net is Supply
  port gnd: Net is Return
  port en: Net is Input
  require(vin, voltage: 1.6V .. 6V, because: "ds recommended operating conditions")
}
```

A `default` or an `override` with a query narrows whole scopes ("automotive grade in this block"), and a `check` module
states what no part may be ("nothing marked not recommended for new designs"). Which definitions count at all is the order
of `libraries` in the context, whose offers the order of `supply` (@production).

== Alternates are verified, not listed

In classic tools an alternate is a second part number someone typed into a BOM column, and nobody checks that
it works. Here an alternate is a candidate the design has been *checked with*:

- *Drop-in alternates* have the same pads and pin mapping. The resolver confirms that every bound, every pin
  requirement and every test holds for each one. Its results are recorded per alternate, including which
  field has the least margin.
  Of all that fit, those of another maker come first, then those of the same value, then the cheaper ones: a cheaper value of
  the maker that is bought already is no second source.
- *Footprint-compatible alternates* differ in package dimensions but fit a common land pattern; the
  footprint is generated for the union (IPC density rules applied to the envelope of the candidates).
- *Structural alternates* need different pads, pinout or support parts. They are choices in the design, see
  below.

A part that fails for one alternate (a capacitor whose DC bias derating is worse, an LDO with a different
enable threshold) is reported against that alternate, not discovered at the assembly house.

== Designs that adapt to the part <adaptive>

When the candidates differ structurally, the block around them is a module with the choice as a parameter.
The parameter is set by hand or by a context.

```zap
enum Regulator { Tps7a20, Ap2112, Buck }

module Rail3V3(reg: Regulator = Ap2112) {
  port vin: Power
  port vout: Power

  match reg {
    Tps7a20 => { let u = Tps7a20Circuit() { vin: vin, vout: vout } }   // each brings its own support parts
    Ap2112 => { let u = Ap2112Circuit() { vin: vin, vout: vout } }     //   and layout
    Buck => { let u = BuckCircuit() { vin: vin, vout: vout } }
  }
}
```

- Each arm is a complete sub-design with its own layout, so switching the parameter rebuilds circuit,
  footprint, placement and copper (@construct). The surrounding layout holds because it is constrained
  against the block's declared anchors (@sketch), not against the inside.
- *Multi-footprint land patterns* are the same idea at pad level: one generated pattern that accepts, say,
  SOT-23-5 and SC-70-5, as a `package` with the candidates as parameter.
- All checks and tests run per context, so an arm is verified in the contexts that choose it.

The exhaustive `match` (@datamodel) is what makes this safe: adding a candidate to the enum forces every
dependent block to say what it does with it.

== Choosing: the resolver and its cost

For every open instance the resolver (@resolver) picks from the candidates that satisfy all fields. The
objective is a project setting:

#table(
  columns: (auto, 1fr),
  [Criterion], [Examples],
  [Availability], [In stock at approved suppliers for the build quantity; lead time; number of sources.],
  [Cost], [Unit price at quantity, including price breaks and minimum order quantities.],
  [Consolidation], [Fewer distinct parts and fewer reels: prefer a value and package already on the board
    when it satisfies the requirement (a 10 kΩ 1% where 5% was asked).],
  [Policy], [Approved and preferred lists, market status (@ladders), compliance (RoHS, REACH), country of origin,
    automotive or medical grade.],
  [Assembly], [Parts the chosen assembly house stocks; package sizes it can place.],
  [Stability], [Prefer the choice already pinned, so a rebuild does not reshuffle the BOM (the least-change term of @objective).],
)

The choice, the verified alternates and the reason go into `zap.lock/select/`, one entry for the contexts of a campaign
together (@pinlock). Supply data comes in as a dated snapshot, so a resolution is reproducible even though the market is
not: `zap supply` asks the distributors for the parts the design wants and writes `supply/<layer>/<date>.json` (part number
to offers: distributor, SKU, stock, minimum order, price breaks, lifecycle); the compiler never fetches. `zap lock`
resolves against the newest snapshot and keeps every locked part that still fits; `zap lock --update` chooses the named
instances again.

== Selection is one optimization over the whole design <selection>

Choosing parts instance by instance gives a bad BOM: forty resistors each get their own cheapest part, and the
board ends up with thirty reels. Reuse couples the choices, so selection is solved for the whole build at once.

*Hard and soft.* Everything a part must satisfy (fields, requirements, checks) is a hard
constraint and decides which candidates exist. Everything else is a preference with a weight. The objective is the one
type of all solvers (@objective): money plus weighted scores, never an ordered list. A context states what a point of
score is worth and what a distinct part costs:

```zap
context Proto extends Default {
  quantity: 10 | 30
  plan_quantity: 10
  supply: [shelf("lab-berlin"), jlcpcb]
  selection: Selection {
    distributors: [Jlcpcb],
    fees: { "jlcpcb.library=extended": 3.07USD },     // per distinct part that is not a basic one
    rate: 0.05USD,                                    // one full point of preference score
  }
}
```

The same design resolves differently per context, and contexts with equal inputs share one pinned result (@pinscope). What
counts: total cost at quantity (price breaks, minimum order, the fee per distinct part), availability, what lies on the own
shelf, the preferences of the design, and stability against the previous choice.

*Reuse.* Three mechanisms, from implicit to explicit:

- *Consolidation by the optimizer.* A requirement of `10kΩ ± 5%` is satisfied by the 1% part chosen
  elsewhere; the optimizer takes it when the saved reel outweighs the price difference. What counts as
    acceptable is the *must* layer of the requirement, and its *prefer* layer says whether tighter is wanted,
    indifferent or unwanted (@intent).
- *Nudging values.* Where the design left room (`pull-up: 4.7kΩ .. 10kΩ`), the optimizer may pick the value
  that is already on the board. This is a strong reason to write requirements as ranges instead of numbers.
- *Stated by the designer.* A pair that has to be equal is one value used twice (`component RMatch = Resistor with { .. }`) or a
  relation between fields. Forcing one part or two different lots for two instances (matched pairs, redundancy) cannot be
  said yet.

*Circuits sized as a whole.* A divider has an output, a filter a cutoff; which resistors make it is a question of what can be
bought. `std` has both as blocks one asks for the result:

```zap
let sense = Divider(v_in: 5V, v_out: 3.3V ± 1%, current: 50µA .. 500µA) { top: v5, tap: adc, bot: gnd }
let input = RcFilter(cutoff: 1.6kHz ± 25%) { input: sensor, output: adc_in, gnd: gnd }
```

What makes them so is an `assert` over parts that are still open, and any design can state one: the resistors of the feedback
have to bring `u.v_fb / feedback.ratio` within the output, with the reference and both tolerances at their worst. Selection takes
the cheapest pair that holds it, by the objective above, and keeps a pinned pair as long as it holds. The search is exact, for it
leaves out whole ranges of parts that the assert rules out. Where no pair will do, the lock names the nearest one, what it comes to
and by how much it misses: a wider tolerance, a tighter grade or another reference is the designer's choice.
*Substitutes at build time.* The lock holds, per instance, the primary and the ranked verified
alternates. When the primary is unavailable, `zap lock --update` takes the best part that still satisfies, and otherwise
the instance stays unsolved and says what would have to change (a structural alternate, @adaptive, or a relaxed
requirement). What a build may change against a release is in @change.

*Explaining a choice.* For any instance the tool answers: which candidates existed, which constraint removed
each of the others, what the chosen one costs against the runner-up, and what relaxing one field would save
("allowing 0603 instead of 0402 here removes one reel and 0.4 ct per board"). The last one is how a designer
learns where a requirement is tighter than it needs to be.

Selection across several boards and quantities, the solver as a replaceable interface, factory capabilities,
stock on hand and the question of what a build may change are covered in @production.

#risk[A hard optimization problem][Choosing parts with shared reels, price breaks and multiple sources is a
combinatorial problem that does not solve exactly at scale. The approach: reduce first (group instances with
identical requirements, drop dominated candidates), solve greedily with local improvement under a time budget,
report the gap to a simple lower bound instead of claiming an optimum, and keep the result stable through the
lock. Good and explainable matters more than optimal.]

== The BOM is an output with a history

A BOM is generated, never edited. It exists in several views of the same data:

- *Engineering BOM*: instances grouped by requirement, with the chosen part and verified alternates.
- *Manufacturing BOM* per context: grouped by manufacturer part, with reference designators,
  fitted or not, consumables, and for devices rolled up across boards, cables and mechanical parts
  (@domains).
- *Purchasing view* per build quantity: offers, price breaks, attrition, total cost, lead-time risk.

What purchasing decides flows back as source, not as a spreadsheet: an approval or a ban is a change to the
company catalog (a package of company parts and checks) and arrives in every project by an ordinary
update, visible in the diff and checked by the compiler.

Checks that belong here (level 7 in @verification):

- an instance with a single source, or with no verified alternate;
- a part whose `market` status is obsolete, not recommended for new designs, or with a last-buy date (@ladders);
- a requirement so narrow that only one manufacturer part satisfies it, with the field that causes it;
- a chosen part whose stock does not cover the build;
- a chosen second source that does not state every limit of the part it stands for (`lock.unrated`).

== Where part data comes from

The part source is a port (@ports) with several adapters, and a part is always a component, wherever it comes
from. A context has two stacks (@nextlibs): `libraries` for definitions (the project, its packages, std and its families)
and `supply` for offers and stock.

#table(
  columns: (auto, 1fr, 1fr),
  [Source], [Gives], [Limits],
  [Standard library], [Generic components, package and footprint generators (IPC-7351), E-series, typical
    models.], [No manufacturer parts.],
  [Family generators], [A series as one parametric component: thousands of resistors or capacitors from one
    description of the manufacturer's numbering scheme.], [Has to be written per series; ideal for passives.],
  [Imported libraries], [KiCad symbols, footprints and 3D models; Altium libraries.], [Almost no electrical
    fields; imported parts check weakly until enriched.],
  [Datasheet extraction], [A component drafted by the user's agent from a datasheet, every fact with its page, checked against
    the page and confirmed by a person (`zap datasheet`).], [Its limits count as unknown until every fact is confirmed;
    no check finds a value read from the line of another condition.],
  [Distributor and aggregator data], [Offers, stock, lifecycle, parametric attributes.], [Terms of use, rate
    limits and data quality vary; treated as a snapshot, never as the definition of a part.],
  [Company catalog], [Company parts, approvals, preferred lists.], [Maintained by the team.],
)

#risk[Part data is the cold start][The checks are only as good as the fields on the parts, and no open source
of parts with complete electrical specifications exists that we know of. The plan: family generators for
passives (which are most of a BOM by count), a curated set of common ICs with all requirements of their pins, imported
libraries for everything else with an honest "unchecked" mark, and agent-assisted extraction to grow the set.
The registry of shared parts with review state is what makes this scale; it is a later product, but the part
format must allow provenance and review state from the start (@prolibs).]
