#import "lib.typ": *

= The world model <model>

There are more things one could encode about a component than anyone will ever fill. The model therefore has a
small stable core, an open periphery, and an explicit test for moving a fact from the periphery into the core.

== What earns a place in the core

A fact becomes a typed property only if all four hold:

+ *A decision depends on it.* A compiler check, the part solver, the layout or a generator, DFM and assembly,
  cost or risk. If nothing decides on it, it stays text in its document (@datasheets).
+ *It is shared.* What many parts share (a package, a meaning, a condition) is an entity of its own; what
  belongs to one part is a claim on that part.
+ *It can be had with evidence.* A field no source can fill stays `unknown` forever; it waits.
+ *It has identity, a lifecycle or actions* if it is to be an object. Events without a lifecycle stay data.

Everything else is kept untyped: a distributor's free attribute arrives as `attr("Mounting Type", "SMD")` with
its source and moves into the core when a decision starts to need it. This is the integration ladder of
@connections applied to the schema.

== Domains

#table(
  columns: (auto, 1fr, 1fr),
  [Domain], [Entities], [In ZapDesigner today],
  [Actors], [Organization with roles (manufacturer, brand, distributor, fab, EMS), aliases, acquisitions;
    tenant], [`manufacturer` as a string],
  [Identity], [Series (with a part-number grammar), part, orderable, offer, company part (@identity)], [Levels
    2 to 5 of "From requirement to reel" (`docs/05-parts.typ`)],
  [Logical], [Unit (gate), pin, meanings with `is` and `can`, parameters, modes, guards], [`docs/04-fields.typ`,
    meanings and pin specs],
  [Physical], [Package (manufacturer code and standard outline), terminal, pin-to-terminal map, body, height,
    mass, padstack, footprint (derived)], [Unit, symbol, padstack, footprint, part; `PinMap`],
  [Behaviour], [Spec as value set × kind × conditions; curves; models (SPICE, IBIS, thermal, S-parameters)],
    [`provide` and `require` with `when` guards],
  [Process], [Moisture sensitivity level, reflow profile, tape orientation, packaging, assembly library class,
    fab capability], [Partly, in the supply snapshot],
  [Market and compliance], [Market ladder as a timeline, PCN and EOL events, RoHS, REACH, AEC-Q, export and
    customs codes, country of origin], [The `market` ladder],
  [Relations], [`alternate_of` with a verification level, `pin_compatible`, `successor_of`,
    `second_source_of`, `same_die`, `mates_with`], ["Alternates are verified, not listed"],
  [Evidence], [Document revision, anchor, claim, connection, review, activity (@claims)], [`provenance(..)`],
  [Use], [`used_in` a design or lock, fab result, field issue], [The lock file],
)

== Decisions that are expensive to retrofit

#decision[Identities need not be enumerated][A series with a part-number grammar is an *intensional*
identity space: an MPN is decoded and validated on demand (as `zap_parts::YAGEO_RC` already does). Orderables
found in a catalog are *extensional*. "Know every identity" means every series with its grammar plus every
orderable that was found (@identity).]

#decision[Pin, terminal, pad and net are four things][A logical pin may sit on several terminals (six
`IOVDD`, an exposed pad); a terminal may offer several functions (`can`); a terminal may have no pin (a
mechanical tab); a pad is footprint geometry derived from a terminal. ZapDesigner already meets the friction:
port arrays cannot carry per-element `can` sets.]

#decision[A spec is never one number][A spec is a value set (Zap's interval type, exact decimal, not floats),
a kind (`abs_max`, `recommended`, `characteristic` guaranteed, `typical` which is not a bound) and conditions
from a shared vocabulary (`T_A`, `V_IN`, `I_LOAD`, `f`, ...). The shared vocabulary is what makes specs
comparable across parts, which selection and alternates need.]

#decision[The package belongs to the orderable][One datasheet often covers several packages with different
pinouts. The pin map is keyed by part × package, and the orderable fixes the package.]

#decision[Two time axes][Valid time (from which date code a PCN applies) and recorded time (when we learned
it). A PCN that changes a die or a pinout never rewrites what an older lock resolved to.]

#decision[Configuration is part of the part][Specs depend on settings, straps and modes; the database stores
the `when` guards of zapdesigner `docs/04-fields.typ` ("Specs on pins, and specs that depend on configuration"),
otherwise adjustable regulators and microcontrollers cannot be described correctly.]

#decision[One item with interfaces][A purchasable item implements interfaces (`Electrical`, `Mechanical`,
`Purchasable`, `Mateable`, `Assemblable`). Chips, cables, screws, enclosures and DIN-rail gear share the
identity and claim machinery; only their interfaces differ.]

== Where the model lives

#decision[The canonical part model is Zap's std][Interfaces per category (`Resistor`, `Regulator`, `Mcu`,
`Connector`, ...), meanings, the condition vocabulary and package families are Zap source in ZapDesigner's
`std/`. The database stores identities, claims and artifacts generically and types them by those std
definitions. A new category is a std change with review, not a database migration. Extraction and import
write claims and neutral artifacts; Zap source is emitted by the Zap target (@targets).]

#open[Who owns the category interfaces][Inside ZapDesigner's `std/` (one release train) or a separate `std-parts`
package versioned with ZapSourcing. Recommendation: in ZapDesigner's std while the language moves; split when
0.4 is stable.]

== What is deliberately not an object

- Price and stock history: columnar storage; objects hold the current snapshot reference (@supply).
- Full document text, drawings and curve points: in the document or an artifact; claims point into them with
  an anchor.
- Opinions without evidence: only as reviews or fab results on an activity.
- Design-specific choices: in the design and its lock; the part world only learns `used_in`.

== Validation

The model is tested against fifteen hard reference parts (@reference). It counts as stable when all fifteen fit
and a sixteenth needs nothing new.
