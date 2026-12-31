#import "lib.typ": *

= Vision and principles <vision>

== In one sentence

ZapSourcing knows every electrical component that exists and can produce, on demand and with evidence,
whatever a design needs about one of them: its pins and specs, its package, footprint, symbol and 3D body, its
simulation models, its offers, price and stock, and its alternates.

== Why it is its own system

ZapDesigner treats a design as a program; parts are components narrowed by constraints (zapdesigner
`docs/05-parts.typ`). Its checks are only as good as the fields on the parts, and the concept names part data as
the cold start (risk "Part data is the cold start" there). No open source of parts with complete electrical
specifications exists that we know of; the large commercial libraries forbid automated access (@prior). So the
part world has to be built, not bought, and it is large enough to be a product of its own: a compiler
dependency the way a package registry is one for a programming language.

== Goals

- *Know every identity.* Every manufacturer, series, part, orderable and offer that can be found is in the
  identity graph, even with no data attached. A part that is known but empty is a valid state; a part that is
  unknown is a gap (@identity).
- *Everything else is optional and derived.* Footprints, symbols, 3D bodies, pin tables, specs and models are
  artifacts. Each can come from several routes (generated from a package, extracted from a datasheet,
  downloaded, imported, given by a manufacturer), each may turn out to be impossible, and none is produced
  before something asks for it unless it is hot (@derivation).
- *Every value carries its evidence.* Source, document revision, page and table, rule version, confidence,
  licence, visibility. Nothing is overwritten; a reducer chooses what is shown (@claims).
- *Generate, do not draw.* A few thousand parametric package generators plus per-part pin tables replace
  millions of hand-drawn footprints. Geometry follows the fab and density profile instead of being fixed once.
- *One model with ZapDesigner.* The canonical part model is Zap's standard library: components, meanings,
  specs, packages. The database stores Zap-typed facts with provenance; it does not define a
  second schema that drifts (@model).
  - *Many targets, none special.* Footprints, symbols and bodies are neutral artifacts; Zap, KiCad, Altium and
    the web demo are targets that emit from them with a fidelity report and a licence check (@targets).
- *Every ingestion variant, one core.* Bulk catalogs, change feeds, webhooks, live getters, documents,
  vendor downloads, web portals without an API and pass-through tools are connections with declared
  capabilities in front of the same identity, claim and derivation core (@connections).
- *Supply is live input, not master data.* Prices and stock are fetched with the user's keys, pinned in a
  snapshot for a build and never become the definition of a part (@supply).
- *Offline and reproducible.* A design's lock pins artifact hashes; a build works from a local mirror without
  network (@consumers).

== Scope and non-goals (for now)

- Electrical components for PCB assembly first: passives, discretes, ICs, connectors, electromechanics,
  modules. The model admits cables, mechanical parts and cabinet gear from the start, because ZapDesigner
  spans pad to plant (zapdesigner `docs/15-domains.typ`); their data follows later.
- No marketplace and no ordering on our own account. Orders go out through the user's distributor or EMS
  accounts as actions (@connections).
- No crawling of sources whose terms forbid it, and no redistribution of tainted geometry (@trust).
- No field solver, no SPICE engine of our own: models are artifacts that attached engines consume.

== The basic decisions

#table(
  columns: (auto, 1fr),
  [Decision], [Choice],
  [What is complete], [Identities (extensional where enumerated, intensional where a series grammar generates
    them). Nothing else.],
  [How values are stored], [As immutable claims with provenance; a reducer per property projects the current
    value (@claims).],
  [How artifacts appear], [Through a goal-driven derivation engine with alternative routes, memo and a
    negative cache; push marks dirty, pull creates demand (@derivation).],
  [What the schema is], [Generic storage (identity, claims, artifacts, relations) typed by Zap std types
    (@model).],
  [How sources attach], [Connections with a capability manifest and an integration ladder from pass-through to
    modelled (@connections).],
  [Where supply lives], [Per tenant, fetched with a lifetime, snapshotted per build (@supply).],
  [What we build on], [A store of facts of its own, in SQLite or Postgres, with a cache of what rules computed (@model-v2).],
)
